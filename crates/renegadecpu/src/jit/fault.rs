// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/fault.rs
//   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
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

//! Host faults in compiled code. Each access that can fault has a slow path, where execution goes on.

use std::cell::Cell;
use std::sync::Once;

use super::grown::Grown;

/// Addresses of accesses and of their slow paths, in order.
pub type Sites = Grown<(u64, u64)>;

thread_local! {
    /// The accesses of the code that this thread runs.
    static CURRENT: Cell<*const Sites> = const { Cell::new(std::ptr::null()) };
}

/// Runs `f`, which enters code that has these accesses.
pub fn guarded<R>(sites: &Sites, f: impl FnOnce() -> R) -> R {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(os::install);
    CURRENT.set(sites);
    let result = f();
    CURRENT.set(std::ptr::null());
    result
}

fn slow_path(pc: u64) -> Option<u64> {
    // SAFETY: the pointer is only set while `guarded` borrows the table.
    let sites = unsafe { CURRENT.get().as_ref() }?;
    let (mut from, mut to) = (0, sites.len());
    while from < to {
        let middle = (from + to) / 2;
        let &(access, slow) = sites.get(middle)?;
        match access.cmp(&pc) {
            std::cmp::Ordering::Equal => return Some(slow),
            std::cmp::Ordering::Less => from = middle + 1,
            std::cmp::Ordering::Greater => to = middle,
        }
    }
    None
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut Exception) -> i32) -> *mut c_void;
    }

    #[repr(C)]
    struct Exception {
        /// Starts with the code.
        record: *const u32,
        context: *mut u8,
    }

    pub fn install() {
        // SAFETY: the handler is a plain function that stays valid.
        let added = unsafe { AddVectoredExceptionHandler(1, handle) };
        assert!(!added.is_null(), "the host does not let Renegade handle faults");
    }

    unsafe extern "system" fn handle(exception: *mut Exception) -> i32 {
        const ACCESS_VIOLATION: u32 = 0xc000_0005;
        const RIP: usize = 0xf8;
        const GO_ON: i32 = -1;
        const NOT_MINE: i32 = 0;
        let exception = &*exception;
        if *exception.record != ACCESS_VIOLATION {
            return NOT_MINE;
        }
        let pc = exception.context.add(RIP).cast::<u64>();
        let Some(target) = super::slow_path(*pc) else { return NOT_MINE };
        *pc = target;
        renegadelog::count!("faults");
        GO_ON
    }
}

#[cfg(target_os = "linux")]
mod os {
    use std::cell::UnsafeCell;
    use std::ffi::c_void;

    /// `struct sigaction` of 64-bit glibc and musl.
    #[repr(C)]
    struct Action {
        handler: usize,
        mask: [u64; 16],
        flags: i32,
        restorer: usize,
    }

    extern "C" {
        fn sigaction(signal: i32, new: *const Action, old: *mut Action) -> i32;
    }

    const SEGMENTATION_FAULT: i32 = 11;

    struct Previous(UnsafeCell<Action>);

    // SAFETY: written once in `install`, before any handler can read it.
    unsafe impl Sync for Previous {}

    static PREVIOUS: Previous = Previous(UnsafeCell::new(Action { handler: 0, mask: [0; 16], flags: 0, restorer: 0 }));

    pub fn install() {
        /// With details, on the alternate stack if there is one, and usable inside itself.
        const FLAGS: i32 = 0x4 | 0x0800_0000 | 0x4000_0000;
        let action = Action { handler: handle as *const () as usize, mask: [0; 16], flags: FLAGS, restorer: 0 };
        // SAFETY: the handler is a plain function that stays valid.
        let result = unsafe { sigaction(SEGMENTATION_FAULT, &action, PREVIOUS.0.get()) };
        assert!(result == 0, "the host does not let Renegade handle faults");
    }

    unsafe extern "C" fn handle(_signal: i32, _info: *const c_void, context: *mut u8) {
        /// The registers start at 40, and RIP is number 16.
        const RIP: usize = 40 + 16 * 8;
        let pc = context.add(RIP).cast::<u64>();
        match super::slow_path(*pc) {
            Some(target) => *pc = target,
            // The instruction runs again and faults with the old handler.
            None => {
                sigaction(SEGMENTATION_FAULT, PREVIOUS.0.get(), std::ptr::null_mut());
            }
        }
    }
}
