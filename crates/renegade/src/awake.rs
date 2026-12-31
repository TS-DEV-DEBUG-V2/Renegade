// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/awake.rs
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

//! Keeps the screen on while someone plays, as nobody touches the mouse then.

/// Asks for it, or does not need it any more. Has to come from the same thread each time.
#[cfg(windows)]
pub fn keep(is_wanted: bool) {
    use std::cell::Cell;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }
    const UNTIL_NEXT: u32 = 0x8000_0000;
    const SCREEN: u32 = 2;
    const COMPUTER: u32 = 1;
    thread_local!(static NOW: Cell<bool> = const { Cell::new(false) });
    if NOW.replace(is_wanted) != is_wanted {
        // SAFETY: only takes a number, and Windows forgets it when the thread ends.
        unsafe { SetThreadExecutionState(if is_wanted { UNTIL_NEXT | SCREEN | COMPUTER } else { UNTIL_NEXT }) };
    }
}

/// Other systems have many ways for that, which all need something that may not be there.
#[cfg(not(windows))]
pub fn keep(_: bool) {}
