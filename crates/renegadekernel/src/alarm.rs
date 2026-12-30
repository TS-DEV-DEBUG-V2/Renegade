// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/alarm.rs
//   Part of: renegaderender - drawing through WebGPU, and showing finished pictures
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

//! A wait that ends at a time, or as soon as another thread rings.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub struct Alarm {
    rung: AtomicBool,
    clock: os::Clock,
}

impl Alarm {
    pub fn new() -> Alarm {
        Alarm { rung: AtomicBool::new(false), clock: os::Clock::new() }
    }

    /// Ends the wait of the thread that this belongs to, or its next one.
    pub fn ring(&self) {
        if !self.rung.swap(true, Ordering::AcqRel) {
            self.clock.ring();
        }
    }

    pub fn is_rung(&self) -> bool {
        self.rung.load(Ordering::Acquire)
    }

    /// Starts anew, and says whether someone rang.
    pub fn reset(&self) -> bool {
        self.rung.swap(false, Ordering::AcqRel)
    }

    /// `true` if someone rang. Without a time, only that ends it.
    pub fn sleep(&self, time: Option<Duration>) -> bool {
        if !self.is_rung() && time.is_none_or(|t| !t.is_zero()) {
            self.clock.sleep(time);
        }
        self.is_rung()
    }
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;
    use std::time::Duration;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16) -> Handle;
        fn SetEvent(event: Handle) -> i32;
        fn CreateWaitableTimerExW(security: *const c_void, name: *const u16, flags: u32, access: u32) -> Handle;
        fn SetWaitableTimer(timer: Handle, due: *const i64, period: i32, f: *const c_void, argument: *const c_void, resume: i32) -> i32;
        fn WaitForMultipleObjects(count: u32, handles: *const Handle, all: i32, milliseconds: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    const FOREVER: u32 = u32::MAX;

    pub struct Clock {
        event: Handle,
        timer: Handle,
    }

    // SAFETY: the handles can be used from any thread.
    unsafe impl Send for Clock {}
    unsafe impl Sync for Clock {}

    impl Clock {
        pub fn new() -> Clock {
            const EXACT: u32 = 2;
            const ALL_ACCESS: u32 = 0x1f_0003;
            // SAFETY: only makes new objects. Windows before 2018 has no exact timers.
            let clock = unsafe {
                let make = |flags| CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), flags, ALL_ACCESS);
                let timer = Some(make(EXACT)).filter(|t| !t.is_null()).unwrap_or_else(|| make(0));
                Clock { event: CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()), timer }
            };
            assert!(!clock.event.is_null() && !clock.timer.is_null(), "the host has no timers left");
            clock
        }

        pub fn ring(&self) {
            // SAFETY: the handle is ours.
            unsafe { SetEvent(self.event) };
        }

        pub fn sleep(&self, time: Option<Duration>) {
            // Negative times count from now, in units of 100 ns.
            let due = time.map(|t| -(t.as_nanos().div_ceil(100).min(i64::MAX as u128) as i64));
            // SAFETY: the handles are ours, and the pointers are to locals.
            unsafe {
                if let Some(due) = &due {
                    SetWaitableTimer(self.timer, due, 0, std::ptr::null(), std::ptr::null(), 0);
                }
                let handles = [self.event, self.timer];
                WaitForMultipleObjects(if due.is_some() { 2 } else { 1 }, handles.as_ptr(), 0, FOREVER);
            }
        }
    }

    impl Drop for Clock {
        fn drop(&mut self) {
            // SAFETY: nobody waits any more, as that takes a reference.
            unsafe {
                CloseHandle(self.event);
                CloseHandle(self.timer);
            }
        }
    }
}

#[cfg(not(windows))]
mod os {
    use std::sync::{Condvar, Mutex, PoisonError};
    use std::time::Duration;

    pub struct Clock {
        rung: Mutex<bool>,
        changed: Condvar,
    }

    impl Clock {
        pub fn new() -> Clock {
            Clock { rung: Mutex::new(false), changed: Condvar::new() }
        }

        pub fn ring(&self) {
            *self.rung.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.changed.notify_all();
        }

        pub fn sleep(&self, time: Option<Duration>) {
            let guard = self.rung.lock().unwrap_or_else(PoisonError::into_inner);
            let mut guard = match time {
                Some(time) => self.changed.wait_timeout_while(guard, time, |rung| !*rung).map_or_else(|e| e.into_inner().0, |g| g.0),
                None => self.changed.wait_while(guard, |rung| !*rung).unwrap_or_else(PoisonError::into_inner),
            };
            *guard = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn ends_by_time_and_by_ringing() {
        let alarm = Alarm::new();
        let start = Instant::now();
        assert!(!alarm.sleep(Some(Duration::from_millis(3))));
        assert!(start.elapsed() >= Duration::from_millis(2));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(5));
                alarm.ring();
            });
            assert!(alarm.sleep(None));
        });
        assert!(alarm.reset() && !alarm.is_rung());
        alarm.ring();
        assert!(alarm.sleep(Some(Duration::from_secs(60))), "ringing before counts as well");
    }
}
