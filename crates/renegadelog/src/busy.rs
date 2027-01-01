// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadelog/src/busy.rs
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

//! How many cycles the threads with a role use in a second. Unlike pictures per second this hardly depends on what else the
//! computer does, so it shows small changes too. Only for when things are counted, see `often`.

use crate::threads::Role;

/// A thread, and its cycles when somebody last asked.
#[cfg(windows)]
struct Thread {
    role: Role,
    handle: isize,
    last: u64,
}

#[cfg(windows)]
mod all {
    use super::{Role, Thread};
    use std::sync::{Mutex, PoisonError};

    static ALL: Mutex<Vec<Thread>> = Mutex::new(Vec::new());

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn OpenThread(access: u32, inherit: i32, id: u32) -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }

    /// From now on the current thread is asked about too.
    pub fn add(role: Role) {
        const ASK: u32 = 0x0800;
        // SAFETY: this only makes a handle, which stays open until the program ends.
        let handle = unsafe { OpenThread(ASK, 0, GetCurrentThreadId()) };
        if handle != 0 {
            ALL.lock().unwrap_or_else(PoisonError::into_inner).push(Thread { role, handle, last: 0 });
        }
    }

    /// Millions of cycles for each thread since the last time.
    pub fn take() -> Vec<(Role, u64)> {
        let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
        let used = |t: &mut Thread| {
            let mut now = t.last;
            // SAFETY: the handle is valid, and may be asked this.
            unsafe { QueryThreadCycleTime(t.handle, &mut now) };
            (t.role, (now - std::mem::replace(&mut t.last, now)) / 1_000_000)
        };
        all.iter_mut().map(used).collect()
    }
}

#[cfg(not(windows))]
mod all {
    pub fn add(_: super::Role) {}

    pub fn take() -> Vec<(super::Role, u64)> {
        Vec::new()
    }
}

pub(crate) use all::{add, take};

#[test]
#[cfg(windows)]
fn work_costs_cycles() {
    add(Role::Background);
    take();
    let sum = (0..50_000_000u64).fold(0, |a, b| std::hint::black_box(a ^ b));
    assert_eq!(std::hint::black_box(sum), sum);
    assert!(take().iter().any(|&(role, cycles)| role == Role::Background && cycles > 5));
}
