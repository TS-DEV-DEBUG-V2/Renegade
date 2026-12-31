// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/ipc.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
//
//   This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
//   runs on Windows and Linux. All of the console's system software is recreated at a high level,
//   guest code is compiled while it runs, and all graphics go through WebGPU.
//
//   Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
//   of the GNU Affero General Public License, as published by the Free Software Foundation. If you
//   let others use a changed version, also over a network, you have to offer them its source code
//   under the same license.
//
//   Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
//   even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
//   Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.
//
//   Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
//   Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
//   Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.
//
//   SPDX-License-Identifier: AGPL-3.0-only
//
// ==================================================================================================

//! Messages between the guest and the services. A message sits in thread-local memory: the kernel's header with
//! handles and buffer descriptors, and inside it the header of the command framework (CMIF, or the smaller TIPC).

use std::cell::RefCell;
use std::rc::Rc;

use crate::svc::result;
use crate::{Object, Process};

const MESSAGE_SIZE: usize = 0x100;
const REQUEST_MAGIC: u32 = u32::from_le_bytes(*b"SFCI");
const REPLY_MAGIC: u32 = u32::from_le_bytes(*b"SFCO");
/// Largest reply buffer that clients may ask a service to use.
const POINTER_BUFFER_SIZE: u16 = 0x8000;
const TIPC_FIRST_COMMAND: u16 = 16;

/// Returned by services for commands they do not have.
pub const UNKNOWN_COMMAND: u32 = 10 | 221 << 9;

pub type ServiceRef = Rc<RefCell<dyn Service>>;

pub trait Service {
    fn name(&self) -> &'static str;
    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32>;

    /// The bytes inside, for the objects that programs hand to applets.
    fn parcel(&self) -> Option<Rc<RefCell<Vec<u8>>>> {
        None
    }
}

#[derive(Clone)]
pub struct Session {
    root: ServiceRef,
    /// The objects of a domain, which share one session. Object 1 is the first.
    domain: Option<Vec<Option<ServiceRef>>>,
}

/// Guest address and size.
pub type Buffer = (u64, u64);

#[derive(Default)]
pub struct Request {
    pub command: u32,
    pub data: Vec<u8>,
    /// Buffers with something in them, in order.
    pub inputs: Vec<Buffer>,
    pub outputs: Vec<Buffer>,
    /// The same with the empty ones, for commands where buffers can be left out.
    pub all_inputs: Vec<Buffer>,
    pub all_outputs: Vec<Buffer>,
    pub handles: Vec<u32>,
    /// Objects that are arguments.
    pub objects: Vec<ServiceRef>,
}

impl Request {
    fn bytes<const N: usize>(&self, at: usize) -> [u8; N] {
        let mut out = [0; N];
        if let Some(data) = self.data.get(at..at + N) {
            out.copy_from_slice(data);
        }
        out
    }

    /// An argument, or 0 beyond the end of the message.
    pub fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.bytes(at))
    }

    pub fn u64(&self, at: usize) -> u64 {
        u64::from_le_bytes(self.bytes(at))
    }

    pub fn input(&self, i: usize) -> Buffer {
        self.inputs.get(i).copied().unwrap_or((0, 0))
    }

    /// The buffer at a place, which has no size if it was left out.
    pub fn input_at(&self, i: usize) -> Buffer {
        self.all_inputs.get(i).copied().unwrap_or((0, 0))
    }

    pub fn output_at(&self, i: usize) -> Buffer {
        self.all_outputs.get(i).copied().unwrap_or((0, 0))
    }

    pub fn output(&self, i: usize) -> Buffer {
        self.outputs.get(i).copied().unwrap_or((0, 0))
    }
}

#[derive(Default)]
pub struct Reply {
    data: Vec<u8>,
    copied: Vec<Object>,
    moved: Vec<Object>,
    pub services: Vec<ServiceRef>,
}

impl Reply {
    pub fn u8(&mut self, v: u8) {
        self.data.push(v);
    }

    /// Values are aligned to their size, as in the structures that clients read.
    pub fn u32(&mut self, v: u32) {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        self.data.extend_from_slice(&v.to_le_bytes());
    }

    pub fn u64(&mut self, v: u64) {
        self.data.resize(self.data.len().next_multiple_of(8), 0);
        self.data.extend_from_slice(&v.to_le_bytes());
    }

    pub fn bytes(&mut self, v: &[u8]) {
        self.data.extend_from_slice(v);
    }

    pub fn copy(&mut self, object: Object) {
        self.copied.push(object);
    }

    pub fn service(&mut self, service: impl Service + 'static) {
        self.services.push(Rc::new(RefCell::new(service)));
    }
}

/// Reads a message word by word. Past the end everything is zero.
struct Words {
    message: [u8; MESSAGE_SIZE],
    at: usize,
}

impl Words {
    fn next(&mut self) -> u32 {
        let word = self.message.get(self.at..self.at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        self.at += 4;
        word
    }
}

struct Message {
    kind: u16,
    request: Request,
    /// The payload, starting at the first aligned byte for CMIF.
    raw: Vec<u8>,
}

fn parse(message: [u8; MESSAGE_SIZE]) -> Message {
    let mut words = Words { message, at: 0 };
    let (first, second) = (words.next(), words.next());
    let count = |at: u32| first >> at & 15;
    let kind = first as u16;
    let mut request = Request::default();
    if second >> 31 != 0 {
        let handles = words.next();
        if handles & 1 != 0 {
            words.at += 8;
        }
        for _ in 0..(handles >> 1 & 15) + (handles >> 5 & 15) {
            request.handles.push(words.next());
        }
    }
    let mut pointers = Vec::new();
    for _ in 0..count(16) {
        let (info, low) = (words.next() as u64, words.next() as u64);
        pointers.push((low | (info >> 12 & 15) << 32 | (info >> 6 & 7) << 36, info >> 16));
    }
    let mut mapped = |n: u32| -> Vec<Buffer> {
        (0..n)
            .map(|_| {
                let (size, low, info) = (words.next() as u64, words.next() as u64, words.next() as u64);
                (low | (info >> 28) << 32 | (info >> 2 & 7) << 36, size | (info >> 24 & 15) << 32)
            })
            .collect()
    };
    let (sent, received, exchanged) = (mapped(count(20)), mapped(count(24)), mapped(count(28)));
    let start = words.at;
    let size = (second & 0x3ff) as usize * 4;
    let end = (start + size).min(MESSAGE_SIZE);
    let from = if kind >= TIPC_FIRST_COMMAND { start } else { start.next_multiple_of(16) };
    let raw = words.message.get(from..end).unwrap_or(&[]).to_vec();
    words.at = start + size;
    let lists = match second >> 10 & 15 {
        0 | 1 => 0,
        2 => 1,
        n => n - 2,
    };
    let mut receive_lists = Vec::new();
    for _ in 0..lists {
        let (low, info) = (words.next() as u64, words.next() as u64);
        receive_lists.push((low | (info & 0xffff) << 32, info >> 16));
    }
    // A buffer that the client did not want to choose a way for comes in both, and one of them is empty.
    let either = |a: &[Buffer], b: &[Buffer]| -> Vec<Buffer> {
        let at = |list: &[Buffer], i: usize| list.get(i).copied().filter(|b| b.1 != 0);
        (0..a.len().max(b.len())).map(|i| at(a, i).or(at(b, i)).unwrap_or((0, 0))).collect()
    };
    request.all_inputs = either(&sent, &pointers);
    request.all_outputs = either(&received, &receive_lists);
    let used = |list: Vec<Buffer>| list.into_iter().filter(|b| b.1 != 0);
    request.inputs = used(sent).chain(used(pointers)).chain(used(exchanged.clone())).collect();
    request.outputs = used(received).chain(used(receive_lists)).chain(used(exchanged)).collect();
    Message { kind, request, raw }
}

fn word(raw: &[u8], at: usize) -> u32 {
    raw.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

impl Process {
    pub(crate) fn open_session(&mut self, root: ServiceRef) -> Object {
        self.sessions.push(Some(Session { root, domain: None }));
        Object::Session(self.sessions.len() - 1)
    }

    /// Makes an event for a service.
    pub(crate) fn new_event(&mut self, signaled: bool) -> Object {
        self.events.push(signaled);
        Object::Event(self.events.len() - 1)
    }

    /// Handles the message at an address, which usually is the running thread's thread-local memory.
    pub(crate) fn request(&mut self, session: usize, at: u64) -> u32 {
        let Ok(message) = self.mem.read::<MESSAGE_SIZE>(at) else { return result::INVALID_ADDRESS };
        let message = parse(message);
        let reply = match message.kind {
            // Close. The client closes its handle as well.
            2 | 15 => return result::OK,
            4 | 6 => self.command(session, message),
            5 | 7 => self.control(session, &message.raw),
            TIPC_FIRST_COMMAND.. => self.tipc_command(session, message),
            _ => return result::INVALID_COMBINATION,
        };
        if std::mem::take(&mut self.retry) {
            return result::RETRY;
        }
        self.mem.write(at, reply).map_or(result::INVALID_ADDRESS, |()| result::OK)
    }

    fn call_service(&mut self, service: &ServiceRef, request: &Request) -> (u32, Reply) {
        let mut reply = Reply::default();
        let mut service = service.borrow_mut();
        let code = service.call(self, request, &mut reply).err().unwrap_or(0);
        if code == UNKNOWN_COMMAND && self.reported.insert((service.name().to_string(), request.command)) {
            let name = crate::services::names::command(service.name(), request.command).unwrap_or("");
            renegadelog::warn!(Service, "{} has no command {} {name} yet", service.name(), request.command);
        }
        renegadelog::counts::REQUESTS.add(1);
        if code != UNKNOWN_COMMAND && !self.retry && self.told.insert((service.name(), request.command, code)) {
            let name = crate::services::names::command(service.name(), request.command);
            let failed = if code == 0 { String::new() } else { format!(", failed with {code:#x}") };
            match name {
                Some(name) => renegadelog::info!(Service, "{}: {name}{failed}", service.name().trim_end_matches(':')),
                None => renegadelog::debug!(Service, "{}: command {}{failed}", service.name(), request.command),
            }
        }
        if code != 0 {
            reply = Reply::default();
        }
        (code, reply)
    }

    fn tipc_command(&mut self, session: usize, mut message: Message) -> [u8; MESSAGE_SIZE] {
        message.request.command = (message.kind - TIPC_FIRST_COMMAND) as u32;
        message.request.data = message.raw;
        let service = self.sessions[session].as_ref().expect("the handle is open").root.clone();
        let (code, reply) = self.call_service(&service, &message.request);
        let mut raw = code.to_le_bytes().to_vec();
        raw.extend_from_slice(&reply.data);
        self.build_reply(message.kind, raw, reply.copied, reply.moved, reply.services)
    }

    fn command(&mut self, session: usize, mut message: Message) -> [u8; MESSAGE_SIZE] {
        let raw = &message.raw;
        let open = self.sessions[session].as_mut().expect("the handle is open");
        let is_domain = open.domain.is_some();
        let mut service = Some(open.root.clone());
        let mut header = 0;
        let mut end = raw.len();
        if let Some(objects) = &mut open.domain {
            header = 16;
            let (kind, id) = (word(raw, 0), word(raw, 4) as usize);
            let object = id.checked_sub(1).and_then(|i| objects.get_mut(i));
            if kind & 0xff == 2 {
                if let Some(object) = object {
                    *object = None;
                }
                return self.framework_reply(0, Reply::default(), Some(session));
            }
            service = object.and_then(|o| o.clone());
            end = end.min(16 + (kind >> 16) as usize);
            // Their numbers follow the data.
            for i in 0..(kind >> 8 & 0xff) as usize {
                let id = word(raw, 16 + (kind >> 16) as usize + i * 4) as usize;
                let object = id.checked_sub(1).and_then(|i| objects.get(i)).and_then(|o| o.clone());
                message.request.objects.extend(object);
            }
        }
        if !is_domain {
            // Here they are sessions of their own.
            let handles = std::mem::take(&mut message.request.handles);
            for &handle in &handles {
                if let Some(&Object::Session(i)) = self.handles.get(&handle) {
                    message.request.objects.extend(self.sessions[i].as_ref().map(|s| s.root.clone()));
                }
            }
            message.request.handles = handles;
        }
        let framework = raw.get(header..end).unwrap_or(&[]);
        let (code, reply) = match service {
            Some(service) if word(framework, 0) == REQUEST_MAGIC => {
                message.request.command = word(framework, 8);
                message.request.data = framework.get(16..).unwrap_or(&[]).to_vec();
                self.call_service(&service, &message.request)
            }
            _ => (UNKNOWN_COMMAND, Reply::default()),
        };
        self.framework_reply(code, reply, is_domain.then_some(session))
    }

    fn framework_reply(&mut self, code: u32, mut reply: Reply, domain: Option<usize>) -> [u8; MESSAGE_SIZE] {
        let mut ids = Vec::new();
        let objects = domain.and_then(|s| self.sessions[s].as_mut()).and_then(|s| s.domain.as_mut());
        let is_domain = objects.is_some();
        if let Some(objects) = objects {
            for service in reply.services.drain(..) {
                objects.push(Some(service));
                ids.push(objects.len() as u32);
            }
        }
        let mut raw = Vec::new();
        if is_domain {
            for v in [ids.len() as u32, 0, 0, 0] {
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
        for v in [REPLY_MAGIC, 0, code, 0] {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        raw.extend_from_slice(&reply.data);
        raw.resize(raw.len().next_multiple_of(4), 0);
        for id in ids {
            raw.extend_from_slice(&id.to_le_bytes());
        }
        self.build_reply(0, raw, reply.copied, reply.moved, reply.services)
    }

    fn control(&mut self, session: usize, raw: &[u8]) -> [u8; MESSAGE_SIZE] {
        let mut reply = Reply::default();
        let open = self.sessions[session].as_mut().expect("the handle is open");
        let code = match word(raw, 8) {
            0 => {
                let root = open.root.clone();
                open.domain.get_or_insert_with(|| vec![Some(root)]);
                reply.u32(1);
                0
            }
            // Clones share the session, and so its domain.
            2 | 4 => {
                reply.moved.push(Object::Session(session));
                0
            }
            3 => {
                reply.bytes(&POINTER_BUFFER_SIZE.to_le_bytes());
                0
            }
            _ => UNKNOWN_COMMAND,
        };
        self.framework_reply(code, reply, None)
    }

    fn build_reply(
        &mut self,
        kind: u16,
        raw: Vec<u8>,
        copied: Vec<Object>,
        mut moved: Vec<Object>,
        services: Vec<ServiceRef>,
    ) -> [u8; MESSAGE_SIZE] {
        for service in services {
            moved.push(self.open_session(service));
        }
        let mut out = vec![0; 8];
        if !copied.is_empty() || !moved.is_empty() {
            out.extend_from_slice(&((copied.len() << 1 | moved.len() << 5) as u32).to_le_bytes());
            for object in copied.iter().chain(&moved) {
                let handle = self.add_handle(*object);
                out.extend_from_slice(&handle.to_le_bytes());
            }
        }
        let start = out.len();
        let tipc = kind >= TIPC_FIRST_COMMAND;
        if !tipc {
            out.resize(start.next_multiple_of(16), 0);
        }
        out.extend_from_slice(&raw);
        // The size always counts the 16 bytes that alignment may take.
        let size = if tipc { raw.len() } else { raw.len() + 16 };
        let handles = if start > 8 { 1u32 << 31 } else { 0 };
        out[..4].copy_from_slice(&(kind as u32).to_le_bytes());
        out[4..8].copy_from_slice(&(size.div_ceil(4) as u32 | handles).to_le_bytes());
        assert!(out.len() <= MESSAGE_SIZE, "a service replied with too much data");
        out.resize(MESSAGE_SIZE, 0);
        out.try_into().unwrap()
    }
}
