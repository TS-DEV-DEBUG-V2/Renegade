// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/sync.rs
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

//! Waiting and waking: objects, locks, condition variables and address arbitration.

use std::time::{Duration, Instant};

use crate::svc::result;
use crate::{Object, Process, State};

/// Set in a lock word when other threads wait for it.
const HAS_WAITERS: u32 = 0x4000_0000;

impl Process {
    pub(crate) fn read_u32(&self, at: u64) -> Option<u32> {
        self.mem.read(at).ok().map(u32::from_le_bytes)
    }

    fn write_u32(&mut self, at: u64, v: u32) -> bool {
        self.mem.write(at, v.to_le_bytes()).is_ok()
    }

    /// Blocks the running thread. A negative timeout waits for ever.
    pub(crate) fn block(&mut self, state: State, timeout: Option<i64>) {
        let thread = &mut self.threads[self.current];
        thread.state = state;
        // Timeouts too long for the host clock count as endless.
        thread.deadline = timeout
            .and_then(|ns| u64::try_from(ns).ok())
            .and_then(|ns| Instant::now().checked_add(Duration::from_nanos(ns)));
    }

    /// Makes a thread ready, with `code` as the result of the call it was blocked in.
    pub(crate) fn wake(&mut self, thread: usize, code: u32) {
        let t = &mut self.threads[thread];
        t.state = State::Ready;
        t.deadline = None;
        t.cpu.x[0] = code as u64;
        self.line_up(thread);
    }

    /// Lets the running thread make the call that it is in once more, a little later.
    pub(crate) fn call_again(&mut self) {
        const DELAY: i64 = 1_000_000;
        self.call_again_after(DELAY);
    }

    pub(crate) fn call_again_after(&mut self, delay: i64) {
        const CALL_SIZE: u64 = 4;
        self.threads[self.current].cpu.pc -= CALL_SIZE;
        self.block(State::CallingAgain, Some(delay));
    }

    pub(crate) fn expire_waits(&mut self, now: Instant) {
        for i in 0..self.threads.len() {
            if self.threads[i].deadline.is_some_and(|d| d <= now) {
                if self.threads[i].state == State::CallingAgain {
                    // The arguments of the call are still in the registers.
                    (self.threads[i].state, self.threads[i].deadline) = (State::Ready, None);
                    self.line_up(i);
                    continue;
                }
                let code = if self.threads[i].state == State::Sleeping { result::OK } else { result::TIMED_OUT };
                self.wake(i, code);
            }
        }
    }

    /// Blocked threads that match, the most important first.
    fn waiters(&self, matches: impl Fn(&State) -> bool) -> Vec<usize> {
        let mut found: Vec<usize> = (0..self.threads.len()).filter(|&i| matches(&self.threads[i].state)).collect();
        found.sort_by_key(|&i| self.threads[i].effective);
        found
    }

    pub(crate) fn sleep(&mut self, ns: i64) {
        // Zero and below mean different kinds of yield.
        if ns > 0 {
            self.block(State::Sleeping, Some(ns));
        } else {
            self.line_up(self.current);
        }
    }

    // Objects.

    fn is_signaled(&self, object: Object) -> bool {
        match object {
            Object::Thread(i) => self.threads[i].state == State::Dead,
            Object::Event(i) => self.events[i],
            Object::Session(_) | Object::Shared(_) | Object::Limits => false,
        }
    }

    pub(crate) fn wait_objects(&mut self, objects: Vec<Object>, timeout: i64) -> u32 {
        if let Some(i) = objects.iter().position(|&o| self.is_signaled(o)) {
            self.threads[self.current].cpu.x[1] = i as u64;
            return result::OK;
        }
        if std::mem::take(&mut self.threads[self.current].cancelled) {
            return result::CANCELLED;
        }
        if timeout != 0 {
            self.block(State::WaitingObjects(objects), Some(timeout));
        }
        result::TIMED_OUT
    }

    /// Ends a thread's wait for objects, or the next one if it does not wait now.
    pub(crate) fn cancel_wait(&mut self, thread: usize) {
        match self.threads[thread].state {
            State::WaitingObjects(_) => self.wake(thread, result::CANCELLED),
            _ => self.threads[thread].cancelled = true,
        }
    }

    /// Wakes the threads waiting for `object`, which has just been signaled.
    pub(crate) fn notify(&mut self, object: Object) {
        for i in 0..self.threads.len() {
            let State::WaitingObjects(objects) = &self.threads[i].state else { continue };
            if let Some(index) = objects.iter().position(|&o| o == object) {
                self.threads[i].cpu.x[1] = index as u64;
                self.wake(i, result::OK);
            }
        }
    }

    /// Threads that hold a lock run as soon as the most important one that waits for it would.
    pub(crate) fn inherit_priorities(&mut self) {
        for t in &mut self.threads {
            t.effective = t.priority;
        }
        // The owner of a lock may wait for another one.
        loop {
            let mut changed = false;
            for i in 0..self.threads.len() {
                let State::WaitingLock { owner, .. } = self.threads[i].state else { continue };
                if self.threads[i].effective < self.threads[owner].effective {
                    self.threads[owner].effective = self.threads[i].effective;
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    // Locks. The word holds the owner's handle, and the guest only calls the kernel when there is contention.

    pub(crate) fn lock(&mut self, owner: u32, mutex: u64, tag: u32) -> u32 {
        match self.read_u32(mutex) {
            None => result::INVALID_ADDRESS,
            Some(word) if word == owner | HAS_WAITERS => {
                let Some(owner) = self.thread(owner) else { return result::INVALID_HANDLE };
                self.block(State::WaitingLock { mutex, tag, owner }, None);
                self.inherit_priorities();
                result::OK
            }
            // The owner let go in the meantime, and the guest tries again.
            Some(_) => result::OK,
        }
    }

    pub(crate) fn unlock(&mut self, mutex: u64) -> u32 {
        let waiters = self.waiters(|s| matches!(s, State::WaitingLock { mutex: m, .. } if *m == mutex));
        let mut word = 0;
        if let Some(&next) = waiters.first() {
            if let State::WaitingLock { tag, .. } = self.threads[next].state {
                word = tag | if waiters.len() > 1 { HAS_WAITERS } else { 0 };
            }
        }
        if !self.write_u32(mutex, word) {
            return result::INVALID_ADDRESS;
        }
        if let Some(&next) = waiters.first() {
            for &i in &waiters[1..] {
                if let State::WaitingLock { owner, .. } = &mut self.threads[i].state {
                    *owner = next;
                }
            }
            self.wake(next, result::OK);
            self.inherit_priorities();
        }
        result::OK
    }

    pub(crate) fn wait_condition(&mut self, mutex: u64, condition: u64, tag: u32, timeout: i64) -> u32 {
        if !self.write_u32(condition, 1) {
            return result::INVALID_ADDRESS;
        }
        let code = self.unlock(mutex);
        if code != result::OK || timeout == 0 {
            return if code != result::OK { code } else { result::TIMED_OUT };
        }
        self.block(State::WaitingCondition { mutex, condition, tag }, Some(timeout));
        result::OK
    }

    /// Wakes up to `count` threads, or all of them if it is not positive. Each has to get its lock back first.
    pub(crate) fn signal_condition(&mut self, condition: u64, count: i32) {
        let waiters = self.waiters(|s| matches!(s, State::WaitingCondition { condition: c, .. } if *c == condition));
        let count = if count > 0 { count as usize } else { usize::MAX };
        for &i in waiters.iter().take(count) {
            let State::WaitingCondition { mutex, tag, .. } = self.threads[i].state else { continue };
            // Threads that run now may take the lock without the kernel.
            let word = self.mem.update(mutex, |word| Some(if word == 0 { tag } else { word | HAS_WAITERS }));
            match word {
                Ok(0) => self.wake(i, result::OK),
                Ok(word) => {
                    let Some(owner) = self.thread(word & !HAS_WAITERS) else {
                        self.wake(i, result::INVALID_STATE);
                        continue;
                    };
                    self.threads[i].state = State::WaitingLock { mutex, tag, owner };
                    self.threads[i].deadline = None;
                    self.inherit_priorities();
                }
                Err(_) => self.wake(i, result::INVALID_ADDRESS),
            }
        }
        if waiters.len() <= count {
            self.write_u32(condition, 0);
        }
    }

    // Address arbitration.

    pub(crate) fn wait_address(&mut self, at: u64, kind: u64, value: i32, timeout: i64) -> u32 {
        let waits = |word: i32| if kind == 2 { word == value } else { word < value };
        let word = match kind {
            0 | 2 => self.read_u32(at),
            1 => self.mem.update(at, |word| waits(word as i32).then_some(word.wrapping_sub(1))).ok(),
            _ => return result::INVALID_ENUM,
        };
        match word {
            None => return result::INVALID_ADDRESS,
            Some(word) if !waits(word as i32) => return result::INVALID_STATE,
            Some(_) => {}
        }
        if timeout != 0 {
            self.block(State::WaitingAddress(at), Some(timeout));
        }
        result::TIMED_OUT
    }

    pub(crate) fn signal_address(&mut self, at: u64, kind: u64, value: i32, count: i32) -> u32 {
        let waiters = self.waiters(|s| *s == State::WaitingAddress(at));
        let all = count <= 0;
        let count = if all { usize::MAX } else { count as usize };
        if kind != 0 {
            let new = match kind {
                1 => value.wrapping_add(1),
                2 if waiters.is_empty() => value.wrapping_add(1),
                2 if all => value.wrapping_sub(2),
                2 if waiters.len() <= count => value.wrapping_sub(1),
                2 => value,
                _ => return result::INVALID_ENUM,
            };
            match self.mem.update(at, |word| (word as i32 == value).then_some(new as u32)) {
                Ok(word) if word as i32 != value => return result::INVALID_STATE,
                Ok(_) => {}
                Err(_) => return result::INVALID_ADDRESS,
            }
        }
        for &i in waiters.iter().take(count) {
            self.wake(i, result::OK);
        }
        result::OK
    }
}
