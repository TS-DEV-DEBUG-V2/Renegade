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

use crate::{services, state, End, Object, Process, State, CORES, TOTAL_MEMORY};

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
    pub const INVALID_CORE: u32 = 1 | 113 << 9;
    pub const INVALID_RANGE: u32 = 1 | 110 << 9;
    pub const BUSY: u32 = 1 | 122 << 9;
}

use crate::calls::WAIT_IF_EQUAL_WIDE;
use crate::small_calls;
use result::*;

/// Nanoseconds in which any thread gets to the end of its turn.
const SHORT_WAIT: i64 = 50_000;
const CURRENT_THREAD: u32 = 0xffff_8000;
pub const CURRENT_PROCESS: u32 = 0xffff_8001;
const PROCESS_ID: u64 = 0x51;
const HEAP_ALIGN: u64 = 0x20_0000;
const MAX_WAIT_OBJECTS: u64 = 0x40;
const MAX_DEBUG_STRING: u64 = 0x1_0000;
/// `Break` with this bit only informs a debugger.
const BREAK_NOTIFY: u64 = 0x8000_0000;
/// Cores and priorities an application may use.
const CORE_MASK: u64 = 0b111;
/// What to ask for to get the limits of the process, and how many threads they allow.
const LIMITS: u32 = 9;
const THREADS: u64 = 800;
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
        let mut x: [u64; 8] = self.threads[me].cpu.x[..8].try_into().unwrap();
        if self.is_32 {
            x = small_calls::arguments(number, x.map(|v| v as u32));
            if self.call(number, x) {
                small_calls::split_results(number, &mut self.threads[me].cpu);
            }
        } else {
            self.call(number, x);
        }
    }

    /// Returns whether the call is done and its results are in the registers.
    fn call(&mut self, number: u16, x: [u64; 8]) -> bool {
        let me = self.current;
        let w = x.map(|v| v as u32);
        // Calls that return a value pass it here for X1.
        let mut out = None;
        let status = match number {
            0x01 => {
                let status = self.set_heap_size(x[1]);
                out = Some(self.places.heap.0);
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
                return false;
            }
            0x08 => {
                renegadelog::info!(Kernel, "New thread {} at {}, priority {}", self.threads.len(), self.locate(x[1]), w[4]);
                out = Some(self.create_thread(x[1], x[2], x[3], w[4], w[5]) as u64);
                OK
            }
            0x09 => match self.thread(w[0]) {
                Some(i) if self.threads[i].state == State::Created => {
                    self.threads[i].state = State::Ready;
                    self.line_up(i);
                    OK
                }
                Some(_) => INVALID_STATE,
                None => INVALID_HANDLE,
            },
            0x0a => {
                renegadelog::info!(Kernel, "Thread {me} ended");
                self.threads[me].state = State::Dead;
                self.notify(Object::Thread(me));
                return false;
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
                self.line_up(i);
                self.inherit_priorities();
                OK
            }),
            0x0e => self.thread(w[2]).map_or(INVALID_HANDLE, |i| {
                out = Some(self.threads[i].core as u64);
                self.threads[me].cpu.x[2] = self.threads[i].cores;
                OK
            }),
            0x0f => self.thread(w[0]).map_or(INVALID_HANDLE, |i| {
                self.set_cores(i, w[1] as i32, x[2])
            }),
            0x10 => {
                self.threads[me].cpu.x[0] = self.threads[me].core as u64;
                return true;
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
                Err(e) => {
                    renegadelog::warn!(Kernel, "{:#x} bytes at {:#x} cannot be shared: {e:?}", x[2], x[1]);
                    code(Err(e))
                }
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
            0x21..=0x23 => {
                // The message is in thread-local memory or a buffer. An answer that comes later is there at once.
                let (handle, at) = match number {
                    0x21 => (w[0], self.threads[me].cpu.tpidrro),
                    0x22 => (w[2], x[0]),
                    _ => (w[3], x[1]),
                };
                match self.handles.get(&handle) {
                    Some(&Object::Session(i)) => match self.request(i, at) {
                        RETRY => {
                            self.call_again();
                            return false;
                        }
                        OK if number == 0x23 => {
                            let event = self.new_event(true);
                            out = Some(self.add_handle(event) as u64);
                            OK
                        }
                        status => status,
                    },
                    _ => INVALID_HANDLE,
                }
            }
            0x1e => {
                self.threads[me].cpu.x[0] = crate::ticks();
                return true;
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
                self.end = Some(End::Aborted { reason: x[0], pc: self.place_of_call() });
                return false;
            }
            0x27 => self.output_debug_string(x[0], x[1]),
            // Flushing caches, and telling the kernel that it may switch threads again.
            0x2a | 0x2b | 0x36 | 0x5c..=0x5f => OK,
            // The making of handles is the only thing that can fail, and they cannot be used up here.
            0x29 if w[1] == LIMITS => {
                out = Some(self.add_handle(Object::Limits) as u64);
                OK
            }
            0x29 => match self.info(w[1], w[2], x[3]) {
                Ok(value) => {
                    out = Some(value);
                    OK
                }
                Err(status) => status,
            },
            0x2c => self.place_memory(x[0], x[1], true),
            0x2d => self.place_memory(x[0], x[1], false),
            0x30 | 0x31 | 0x37 => match (self.handles.get(&w[1]), self.limit(w[2])) {
                (Some(Object::Limits), Some((most, used))) => {
                    out = Some(if number == 0x30 { most } else { used });
                    OK
                }
                (Some(Object::Limits), None) => INVALID_ENUM,
                _ => INVALID_HANDLE,
            },
            0x32 => match self.thread(w[0]) {
                Some(i) if i == me => BUSY,
                // Whoever stops a thread counts on it doing nothing from then on, so it has to be off its core.
                Some(i) if self.threads[i].stopper == Some(me) => {
                    if self.threads[i].running {
                        self.call_again_after(SHORT_WAIT);
                        return false;
                    }
                    self.threads[i].stopper = None;
                    OK
                }
                Some(i) if w[1] > 1 || self.threads[i].paused == (w[1] == 1) => INVALID_STATE,
                Some(i) => {
                    self.threads[i].paused = w[1] == 1;
                    if self.threads[i].paused && self.threads[i].running {
                        self.threads[i].stopper = Some(me);
                        self.call_again_after(SHORT_WAIT);
                        return false;
                    }
                    OK
                }
                None => INVALID_HANDLE,
            },
            0x33 => match self.thread(w[1]) {
                Some(i) if i == me => BUSY,
                Some(i) if !self.threads[i].paused => INVALID_STATE,
                Some(i) => self.thread_context(i, x[0]),
                None => INVALID_HANDLE,
            },
            0x34 if w[1] == WAIT_IF_EQUAL_WIDE => self.wait_address_wide(x[0], x[2], x[3] as i64),
            0x34 => self.wait_address(x[0], w[1] as u64, w[2] as i32, x[3] as i64),
            0x35 => self.signal_address(x[0], w[1] as u64, w[2] as i32, w[3] as i32),
            // Memory for code that a program makes itself.
            0x4b => match self.mem.share(x[1], x[2]) {
                Ok(shared) => {
                    self.shared.push(shared);
                    out = Some(self.add_handle(Object::Shared(self.shared.len() - 1)) as u64);
                    OK
                }
                Err(e) => code(Err(e)),
            },
            0x4c => match (self.handles.get(&w[0]), w[1]) {
                (Some(&Object::Shared(i)), 0 | 1) if self.shared[i].size() == x[3] => {
                    let perm = if w[1] == 0 { Perm::RW } else { Perm(w[4] as u8 & 5) };
                    code(self.mem.map_shared(x[2], &self.shared[i].clone(), perm, state::SHARED))
                }
                (Some(Object::Shared(_)), 2 | 3) => code(self.mem.unmap(x[2], x[3])),
                (Some(Object::Shared(_)), 0 | 1) => INVALID_SIZE,
                (Some(Object::Shared(_)), _) => INVALID_ENUM,
                _ => INVALID_HANDLE,
            },
            0x50 => match x[1] {
                size if size == 0 || size % mem::PAGE_SIZE != 0 || size > TOTAL_MEMORY => INVALID_SIZE,
                size => {
                    self.shared.push(mem::Shared::new(size));
                    out = Some(self.add_handle(Object::Shared(self.shared.len() - 1)) as u64);
                    OK
                }
            },
            0x51 => match self.handles.get(&w[0]) {
                Some(&Object::Shared(i)) if self.shared[i].size() == x[2] => {
                    let perm = if w[3] & 2 != 0 { Perm::RW } else { Perm::R };
                    code(self.mem.map_shared(x[1], &self.shared[i].clone(), perm, state::SHARED))
                }
                Some(&Object::Shared(_)) => INVALID_SIZE,
                _ => INVALID_HANDLE,
            },
            0x52 => code(self.mem.unmap(x[1], x[2])),
            0x6f => match w[1] {
                0 => {
                    out = Some(TOTAL_MEMORY);
                    OK
                }
                1 => {
                    out = Some(self.used_memory());
                    OK
                }
                _ => INVALID_ENUM,
            },
            0x73 if w[0] != CURRENT_PROCESS => INVALID_HANDLE,
            0x73 => match w[3] {
                perm @ (0 | 1 | 3 | 5) => code(self.mem.protect(x[1], x[2], Perm(perm as u8))),
                _ => INVALID_COMBINATION,
            },
            0x45 => {
                self.events.push(false);
                let event = Object::Event(self.events.len() - 1);
                out = Some(self.add_handle(event) as u64);
                self.threads[me].cpu.x[2] = self.add_handle(event) as u64;
                OK
            }
            _ => match self.rare_call(number, &x) {
                Some(status) => status,
                None => {
                    self.end = Some(End::MissingCall { number, pc: self.place_of_call() });
                    return false;
                }
            },
        };
        let cpu = &mut self.threads[me].cpu;
        cpu.x[0] = status as u64;
        if let Some(value) = out.filter(|_| status == OK) {
            cpu.x[1] = value;
        }
        true
    }

    /// Where the running thread made its call.
    fn place_of_call(&self) -> u64 {
        let cpu = &self.threads[self.current].cpu;
        if self.is_32 { cpu.guest_pc() } else { cpu.pc - 4 }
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

    pub(crate) fn thread(&self, handle: u32) -> Option<usize> {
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
        let (base, max) = self.places.heap;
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
    pub(crate) fn map_memory(&mut self, dst: u64, src: u64, size: u64) -> u32 {
        let status = code(self.mem.alias(dst, src, size, Perm::RW, state::STACK));
        if status != OK {
            return status;
        }
        code(self.mem.protect(src, size, Perm::NONE))
    }

    pub(crate) fn unmap_memory(&mut self, dst: u64, src: u64, size: u64) -> u32 {
        let status = code(self.mem.unmap(dst, size));
        if status != OK {
            return status;
        }
        code(self.mem.protect(src, size, Perm::RW))
    }

    pub(crate) fn query_memory(&mut self, out: u64, address: u64) -> u32 {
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

    /// Chooses the cores of a thread.
    fn set_cores(&mut self, thread: usize, core: i32, cores: u64) -> u32 {
        const NO_CHOICE: i32 = -1;
        const USUAL: i32 = -2;
        const KEEP: i32 = -3;
        let (core, cores) = match core {
            USUAL => (self.default_core, 1 << self.default_core),
            _ if cores == 0 || cores >> CORES != 0 => return INVALID_CORE,
            NO_CHOICE | KEEP => {
                let now = self.threads[thread].core;
                (if cores >> now & 1 != 0 { now } else { cores.trailing_zeros() }, cores)
            }
            core if (0..CORES as i32).contains(&core) && cores >> core & 1 != 0 => (core as u32, cores),
            _ => return INVALID_COMBINATION,
        };
        if self.threads[thread].core != core {
            self.line_up(thread);
        }
        (self.threads[thread].core, self.threads[thread].cores) = (core, cores);
        OK
    }

    /// Fills the holes of a range with memory, or takes away what was placed there.
    fn place_memory(&mut self, at: u64, size: u64, add: bool) -> u32 {
        let end = at.wrapping_add(size);
        if at % mem::PAGE_SIZE != 0 {
            return INVALID_ADDRESS;
        }
        if size == 0 || size % mem::PAGE_SIZE != 0 {
            return INVALID_SIZE;
        }
        let (first, room) = self.places.alias;
        if at < first || end < at || end > first + room {
            return INVALID_RANGE;
        }
        let mut parts = Vec::new();
        let mut from = at;
        while from < end {
            let region = self.mem.query(from);
            let to = region.end.min(end);
            match region.state {
                0 if add => parts.push((from, to - from)),
                state::ALIAS if !add => parts.push((from, to - from)),
                0 | state::ALIAS => {}
                _ => return INVALID_MEMORY_STATE,
            }
            from = to;
        }
        let total: u64 = parts.iter().map(|p| p.1).sum();
        if add && self.used_memory() + total > TOTAL_MEMORY {
            return OUT_OF_MEMORY;
        }
        for (from, size) in parts {
            let outcome = if add { self.mem.map(from, size, Perm::RW, state::ALIAS) } else { self.mem.unmap(from, size) };
            if outcome.is_err() {
                return code(outcome);
            }
        }
        self.placed = if add { self.placed + total } else { self.placed - total };
        OK
    }

    fn used_memory(&self) -> u64 {
        self.modules.iter().map(|m| m.1).sum::<u64>() + self.heap_size + self.placed
    }

    /// The most that the process may have of something, and what it has.
    fn limit(&self, which: u32) -> Option<(u64, u64)> {
        let count = |matches: fn(&Object) -> bool| self.handles.values().filter(|o| matches(o)).count() as u64;
        Some(match which {
            0 => (TOTAL_MEMORY, self.used_memory()),
            1 => (THREADS, self.living_threads()),
            2 => (900, count(|o| matches!(o, Object::Event(_)))),
            3 => (200, count(|o| matches!(o, Object::Shared(_)))),
            4 => (933, count(|o| matches!(o, Object::Session(_)))),
            _ => return None,
        })
    }

    fn living_threads(&self) -> u64 {
        self.threads.iter().filter(|t| t.state != State::Dead).count() as u64
    }

    /// Writes the registers of a paused thread, which is how garbage collectors find what it uses.
    fn thread_context(&mut self, thread: usize, out: u64) -> u32 {
        const SIZE: usize = 0x320;
        let cpu = &self.threads[thread].cpu;
        let mut data = Vec::with_capacity(SIZE);
        // X0 to X30 and SP are in the same order.
        let (mut x, pc) = (cpu.x, cpu.guest_pc());
        if cpu.is_32 {
            // What comes after its registers are notes of the translator.
            x[15..].fill(0);
        }
        for v in x.iter().chain([&pc]) {
            data.extend_from_slice(&v.to_le_bytes());
        }
        let f = &cpu.flags;
        let flags = (f.n as u32) << 31 | (f.z as u32) << 30 | (f.c as u32) << 29 | (f.v as u32) << 28;
        data.extend_from_slice(&(flags as u64).to_le_bytes());
        for v in &cpu.v {
            data.extend_from_slice(&v.to_le_bytes());
        }
        data.extend_from_slice(&cpu.fpcr.to_le_bytes());
        data.extend_from_slice(&cpu.fpsr.to_le_bytes());
        data.extend_from_slice(&cpu.tpidr.to_le_bytes());
        debug_assert_eq!(data.len(), SIZE);
        if self.mem.write_bytes(out, &data).is_ok() { OK } else { INVALID_ADDRESS }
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
        let used = self.used_memory();
        match id {
            0 => own(CORE_MASK),
            1 => own(PRIORITY_MASK),
            2 => own(self.places.alias.0),
            3 => own(self.places.alias.1),
            4 => own(self.places.heap.0),
            5 => own(self.places.heap.1),
            6 | 21 => own(self.places.most_memory()),
            7 | 22 => own(used),
            // No debugger is attached.
            8 => Ok(0),
            // Entropy. Fixed, so that runs can be repeated.
            11 if sub < 4 => Ok(0x5265_6e65_6761_6465u64.rotate_left(sub as u32 * 16)),
            11 => Err(INVALID_COMBINATION),
            12 => own(self.places.whole.0),
            13 => own(self.places.whole.1),
            14 => own(self.places.stacks.0),
            15 => own(self.places.stacks.1),
            // None of the system resource is used.
            16 => own(self.system_resource),
            17 | 28 => own(0),
            20 => own(self.places.exceptions()),
            // Time that nothing ran, and that a thread ran. Nobody counts.
            10 => Ok(0),
            25 | 0xf000_0002 => self.thread(handle).map(|_| crate::ticks()).ok_or(INVALID_HANDLE),
            23 => own(1),
            24 => own(THREADS.saturating_sub(self.living_threads())),
            18 => own(self.program_id),
            _ => Err(INVALID_ENUM),
        }
    }
}
