// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/svc.rs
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

//! The supervisor calls. Arguments and results are in X0 to X7, as Switchbrew documents them.

use renegadecpu::mem::{self, Perm};

use crate::{services, state, End, Object, Process, State, ALIAS_REGION, HEAP_REGION, STACK_REGION, TOTAL_MEMORY};

pub mod result {
    pub const OK: u32 = 0;
    /// Never seen by programs: the call has to be made again later.
    pub const RETRY: u32 = u32::MAX;
    pub const INVALID_SIZE: u32 = 0xca01;
    pub const INVALID_ADDRESS: u32 = 0xcc01;
    pub const OUT_OF_MEMORY: u32 = 0xd001;
    pub const INVALID_STATE: u32 = 0xfa01;
    pub const INVALID_MEMORY_STATE: u32 = 0xd401;
    pub const INVALID_HANDLE: u32 = 0xe401;
    pub const TIMED_OUT: u32 = 0xea01;
    pub const CANCELLED: u32 = 1 | 118 << 9;
    pub const INVALID_ENUM: u32 = 0xf001;
    pub const INVALID_COMBINATION: u32 = 0xe801;
    pub const NOT_FOUND: u32 = 0xf201;
    pub const OUT_OF_RANGE: u32 = 0xee01;
}

use result::*;

const CURRENT_THREAD: u32 = 0xffff_8000;
const CURRENT_PROCESS: u32 = 0xffff_8001;
const PROCESS_ID: u64 = 0x51;
const HEAP_ALIGN: u64 = 0x20_0000;
const MAX_WAIT_OBJECTS: u64 = 0x40;
const MAX_DEBUG_STRING: u64 = 0x1_0000;
/// `Break` with this bit only informs a debugger.
const BREAK_NOTIFY: u64 = 0x8000_0000;
/// Cores and priorities an application may use.
const CORE_MASK: u64 = 0b111;
const PRIORITY_MASK: u64 = 0x0fff_ffff_f000_0000;

fn code(outcome: Result<(), mem::Error>) -> u32 {
    match outcome {
        Ok(()) => OK,
        Err(mem::Error::BadRange) => INVALID_ADDRESS,
        Err(mem::Error::AlreadyMapped | mem::Error::NotMapped) => INVALID_MEMORY_STATE,
    }
}

impl Process {
    pub(crate) fn supervisor_call(&mut self, number: u16) {
        let me = self.current;
        let x: [u64; 8] = self.threads[me].cpu.x[..8].try_into().unwrap();
        let w = x.map(|v| v as u32);
        // Calls that return a value pass it here for X1.
        let mut out = None;
        let status = match number {
            0x01 => {
                let status = self.set_heap_size(x[1]);
                out = Some(HEAP_REGION.0);
                status
            }
            0x02 => match w[2] {
                perm @ (0 | 1 | 3) => code(self.mem.protect(x[0], x[1], Perm(perm as u8))),
                _ => INVALID_COMBINATION,
            },
            // Memory attributes only change caching.
            0x03 => OK,
            0x04 => self.map_memory(x[0], x[1], x[2]),
            0x05 => self.unmap_memory(x[0], x[1], x[2]),
            0x06 => {
                out = Some(0);
                self.query_memory(x[0], x[2])
            }
            0x07 => {
                self.end = Some(End::Exited);
                return;
            }
            0x08 => {
                renegadelog::info!(Kernel, "New thread {} at {}, priority {}", self.threads.len(), self.locate(x[1]), w[4]);
                out = Some(self.create_thread(x[1], x[2], x[3], w[4], w[5]) as u64);
                OK
            }
            0x09 => match self.thread(w[0]) {
                Some(i) if self.threads[i].state == State::Created => {
                    self.threads[i].state = State::Ready;
                    OK
                }
                Some(_) => INVALID_STATE,
                None => INVALID_HANDLE,
            },
            0x0a => {
                renegadelog::info!(Kernel, "Thread {me} ended");
                self.threads[me].state = State::Dead;
                self.notify(Object::Thread(me));
                return;
            }
            0x0b => {
                self.sleep(x[0] as i64);
                OK
            }
            0x0c => self.thread(w[1]).map_or(INVALID_HANDLE, |i| {
                out = Some(self.threads[i].priority as u64);
                OK
            }),
            0x0d => self.thread(w[0]).map_or(INVALID_HANDLE, |i| {
                self.threads[i].priority = w[1];
                OK
            }),
            0x0e => self.thread(w[2]).map_or(INVALID_HANDLE, |i| {
                out = Some(self.threads[i].core as u64);
                self.threads[me].cpu.x[2] = CORE_MASK;
                OK
            }),
            0x0f => self.thread(w[0]).map_or(INVALID_HANDLE, |i| {
                if (w[1] as i32) >= 0 {
                    self.threads[i].core = w[1];
                }
                OK
            }),
            0x10 => {
                let core = self.threads[me].core;
                self.threads[me].cpu.x[0] = if (core as i32) < 0 { 0 } else { core as u64 };
                return;
            }
            0x11 => self.event(w[0]).map_or(INVALID_HANDLE, |i| {
                self.events[i] = true;
                self.notify(Object::Event(i));
                OK
            }),
            0x12 => self.event(w[0]).map_or(INVALID_HANDLE, |i| {
                self.events[i] = false;
                OK
            }),
            0x13 => match self.handles.get(&w[0]) {
                Some(&Object::Shared(i)) if self.shared[i].size() == x[2] => {
                    let perm = if w[3] & 2 != 0 { Perm::RW } else { Perm::R };
                    code(self.mem.map_shared(x[1], &self.shared[i].clone(), perm, state::SHARED))
                }
                Some(&Object::Shared(_)) => INVALID_SIZE,
                _ => INVALID_HANDLE,
            },
            0x14 => code(self.mem.unmap(x[1], x[2])),
            0x15 => match self.mem.share(x[1], x[2]) {
                Ok(shared) => {
                    self.shared.push(shared);
                    out = Some(self.add_handle(Object::Shared(self.shared.len() - 1)) as u64);
                    OK
                }
                Err(e) => code(Err(e)),
            },
            0x16 => self.close_handle(w[0]),
            0x17 => match self.event(w[0]) {
                Some(i) if std::mem::take(&mut self.events[i]) => OK,
                Some(_) => INVALID_STATE,
                None => INVALID_HANDLE,
            },
            0x18 => self.wait_synchronization(x[1], w[2] as u64, x[3] as i64),
            0x19 => self.thread(w[0]).map_or(INVALID_HANDLE, |i| {
                self.cancel_wait(i);
                OK
            }),
            0x1a => self.lock(w[0], x[1], w[2]),
            0x1b => self.unlock(x[0]),
            0x1c => self.wait_condition(x[0], x[1], w[2], x[3] as i64),
            0x1d => {
                self.signal_condition(x[0], w[1] as i32);
                OK
            }
            0x1f => match self.read_name(x[1]).as_deref() {
                Some("sm:") => {
                    let session = self.open_session(services::service_manager());
                    out = Some(self.add_handle(session) as u64);
                    OK
                }
                Some(_) => NOT_FOUND,
                None => INVALID_ADDRESS,
            },
            0x21 => match self.handles.get(&w[0]) {
                Some(&Object::Session(i)) => match self.request(i) {
                    RETRY => return self.call_again(),
                    status => status,
                },
                _ => INVALID_HANDLE,
            },
            0x1e => {
                self.threads[me].cpu.x[0] = crate::ticks();
                return;
            }
            0x24 => {
                out = Some(PROCESS_ID);
                OK
            }
            0x25 => self.thread(w[1]).map_or(INVALID_HANDLE, |i| {
                out = Some(i as u64 + 1);
                OK
            }),
            0x26 if x[0] & BREAK_NOTIFY != 0 => OK,
            0x26 => {
                self.end = Some(End::Aborted { reason: x[0], pc: self.threads[me].cpu.pc - 4 });
                return;
            }
            0x27 => self.output_debug_string(x[0], x[1]),
            0x29 => match self.info(w[1], w[2], x[3]) {
                Ok(value) => {
                    out = Some(value);
                    OK
                }
                Err(status) => status,
            },
            0x2c => code(self.mem.map(x[0], x[1], Perm::RW, state::ALIAS)),
            0x2d => code(self.mem.unmap(x[0], x[1])),
            0x34 => self.wait_address(x[0], w[1] as u64, w[2] as i32, x[3] as i64),
            0x35 => self.signal_address(x[0], w[1] as u64, w[2] as i32, w[3] as i32),
            0x45 => {
                self.events.push(false);
                let event = Object::Event(self.events.len() - 1);
                out = Some(self.add_handle(event) as u64);
                self.threads[me].cpu.x[2] = self.add_handle(event) as u64;
                OK
            }
            _ => {
                self.end = Some(End::MissingCall { number, pc: self.threads[me].cpu.pc - 4 });
                return;
            }
        };
        let cpu = &mut self.threads[me].cpu;
        cpu.x[0] = status as u64;
        if let Some(value) = out.filter(|_| status == OK) {
            cpu.x[1] = value;
        }
    }

    fn close_handle(&mut self, handle: u32) -> u32 {
        let Some(object) = self.handles.remove(&handle) else {
            return if handle >= CURRENT_THREAD { OK } else { INVALID_HANDLE };
        };
        if let Object::Session(i) = object {
            if !self.handles.values().any(|&o| o == object) {
                self.sessions[i] = None;
            }
        }
        OK
    }

    /// A port name, which has up to 12 bytes.
    fn read_name(&self, at: u64) -> Option<String> {
        let bytes: [u8; 12] = self.mem.read(at).ok()?;
        let end = bytes.iter().position(|&b| b == 0)?;
        Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    fn thread(&self, handle: u32) -> Option<usize> {
        match self.handles.get(&handle) {
            _ if handle == CURRENT_THREAD => Some(self.current),
            Some(&Object::Thread(i)) => Some(i),
            _ => None,
        }
    }

    fn event(&self, handle: u32) -> Option<usize> {
        match self.handles.get(&handle) {
            Some(&Object::Event(i)) => Some(i),
            _ => None,
        }
    }

    fn set_heap_size(&mut self, size: u64) -> u32 {
        let (base, max) = HEAP_REGION;
        if size % HEAP_ALIGN != 0 || size > max {
            return INVALID_SIZE;
        }
        if size > TOTAL_MEMORY {
            return OUT_OF_MEMORY;
        }
        renegadelog::info!(Kernel, "The heap is now {} MB", size >> 20);
        let old = self.heap_size;
        let status = match size.cmp(&old) {
            std::cmp::Ordering::Greater => code(self.mem.map(base + old, size - old, Perm::RW, state::HEAP)),
            std::cmp::Ordering::Less => code(self.mem.unmap(base + size, old - size)),
            std::cmp::Ordering::Equal => OK,
        };
        if status == OK {
            self.heap_size = size;
        }
        status
    }

    /// Moves `src` to `dst`, as is done for thread stacks: the source is inaccessible until it is unmapped again.
    fn map_memory(&mut self, dst: u64, src: u64, size: u64) -> u32 {
        let status = code(self.mem.alias(dst, src, size, Perm::RW, state::STACK));
        if status != OK {
            return status;
        }
        code(self.mem.protect(src, size, Perm::NONE))
    }

    fn unmap_memory(&mut self, dst: u64, src: u64, size: u64) -> u32 {
        let status = code(self.mem.unmap(dst, size));
        if status != OK {
            return status;
        }
        code(self.mem.protect(src, size, Perm::RW))
    }

    fn query_memory(&mut self, out: u64, address: u64) -> u32 {
        let region = self.mem.query(address);
        let outside = address >> mem::ADDR_BITS != 0;
        let (start, size) = if outside {
            (1 << mem::ADDR_BITS, 0u64.wrapping_sub(1 << mem::ADDR_BITS))
        } else {
            (region.start, region.end - region.start)
        };
        let mut info = Vec::with_capacity(0x28);
        info.extend_from_slice(&start.to_le_bytes());
        info.extend_from_slice(&size.to_le_bytes());
        // State, attributes, permissions, two reference counts and padding.
        for v in [if outside { state::OUTSIDE } else { region.state }, 0, region.perm.0 as u32, 0, 0, 0] {
            info.extend_from_slice(&v.to_le_bytes());
        }
        if self.mem.write_bytes(out, &info).is_ok() { OK } else { INVALID_ADDRESS }
    }

    fn wait_synchronization(&mut self, handles: u64, count: u64, timeout: i64) -> u32 {
        if count > MAX_WAIT_OBJECTS {
            return OUT_OF_RANGE;
        }
        let mut objects = Vec::new();
        for i in 0..count {
            let Some(handle) = self.read_u32(handles.wrapping_add(i * 4)) else { return INVALID_ADDRESS };
            match self.handles.get(&handle) {
                Some(&object) => objects.push(object),
                None => return INVALID_HANDLE,
            }
        }
        self.wait_objects(objects, timeout)
    }

    fn output_debug_string(&mut self, at: u64, len: u64) -> u32 {
        let mut text = vec![0; len.min(MAX_DEBUG_STRING) as usize];
        if self.mem.read_bytes(at, &mut text).is_err() {
            return INVALID_ADDRESS;
        }
        self.output.extend_from_slice(&text);
        OK
    }

    fn info(&self, id: u32, handle: u32, sub: u64) -> Result<u64, u32> {
        let own = |value| if handle == CURRENT_PROCESS { Ok(value) } else { Err(INVALID_HANDLE) };
        let modules: u64 = self.modules.iter().map(|m| m.1).sum();
        let used = modules + self.heap_size;
        match id {
            0 => own(CORE_MASK),
            1 => own(PRIORITY_MASK),
            2 => own(ALIAS_REGION.0),
            3 => own(ALIAS_REGION.1),
            4 => own(HEAP_REGION.0),
            5 => own(HEAP_REGION.1),
            6 | 21 => own(TOTAL_MEMORY),
            7 | 22 => own(used),
            // No debugger is attached.
            8 => Ok(0),
            // Entropy. Fixed, so that runs can be repeated.
            11 if sub < 4 => Ok(0x5265_6e65_6761_6465u64.rotate_left(sub as u32 * 16)),
            11 => Err(INVALID_COMBINATION),
            12 => own(0x800_0000),
            13 => own((1 << mem::ADDR_BITS) - 0x800_0000),
            14 => own(STACK_REGION.0),
            15 => own(STACK_REGION.1),
            // No system resource, and no exception context.
            16 | 17 | 20 => own(0),
            18 => own(self.program_id),
            _ => Err(INVALID_ENUM),
        }
    }
}
