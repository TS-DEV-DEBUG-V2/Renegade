// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/clock.rs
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

//! The time of day where the user is.

/// Hours and minutes. `None` where the host does not tell.
#[cfg(windows)]
pub fn now() -> Option<(u16, u16)> {
    // Year, month, day of the week, day, hour, minute, second, and thousandths.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut [u16; 8]);
    }
    let mut time = [0; 8];
    // SAFETY: It fills eight numbers of 16 bits, and there is room for them.
    unsafe { GetLocalTime(&mut time) };
    Some((time[4], time[5]))
}

#[cfg(not(windows))]
pub fn now() -> Option<(u16, u16)> {
    None
}

#[test]
fn the_time_is_possible() {
    if let Some((hours, minutes)) = now() {
        assert!(hours < 24 && minutes < 60);
    }
}
