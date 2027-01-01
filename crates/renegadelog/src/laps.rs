// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadelog/src/laps.rs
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

//! Tells how long each part of some work takes that happens thousands of times a second, which is too short for looking at the
//! clock. `lap!("part")` after each part counts what passed on this thread since the last lap, in units of the host's counter.
//! Like everything in `often`, it does nothing unless it was asked for.

use std::cell::Cell;

thread_local!(static LAST: Cell<u64> = const { Cell::new(0) });

fn now() -> u64 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: all of these processors have it.
    return unsafe { std::arch::x86_64::_rdtsc() };
    #[cfg(not(target_arch = "x86_64"))]
    return crate::START.elapsed().as_nanos() as u64;
}

/// What passed since this was called the last time.
pub fn passed() -> u64 {
    LAST.with(|last| {
        let now = now();
        now.saturating_sub(last.replace(now))
    })
}

/// Counts what passed since the last lap of this thread.
#[macro_export]
macro_rules! lap {
    ($name:literal) => {
        $crate::count!($name, $crate::laps::passed())
    };
}

#[test]
fn laps_follow_each_other() {
    passed();
    let first = passed();
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert!(passed() > first);
}
