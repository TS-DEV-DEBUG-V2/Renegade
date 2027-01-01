// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/returns.rs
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


//! Finds who called a function in 32-bit code that keeps no list of its callers, as most libraries do not.

use crate::Process;

/// The instruction in front of a place that is returned to.
fn is_call(word: u32) -> bool {
    // BL to some place, and BLX to what is in a register.
    word & 0x0f00_0000 == 0x0b00_0000 || word & 0x0fff_fff0 == 0x012f_ff30
}

impl Process {
    /// Everything on the stack that looks like a place to return to. Some may be left from earlier calls.
    pub(crate) fn maybe_callers(&self, stack: u64) -> Vec<u64> {
        const LOOKED_AT: u64 = 0x1000;
        const MOST: usize = 32;
        let word = |at: u64| self.mem.read::<4>(at).ok().map(u32::from_le_bytes);
        let places = (stack & !3..stack + LOOKED_AT).step_by(4).map_while(word).map(u64::from);
        let is_code = |at: u64| at % 4 == 0 && self.modules.iter().any(|&(from, size)| (from + 4..from + size).contains(&at));
        places.filter(|&at| is_code(at) && word(at - 4).is_some_and(is_call)).take(MOST).collect()
    }
}

#[test]
fn calls_are_known() {
    // BL, BLX R3 and BLEQ, but not B and not MOV.
    assert!([0xebff_fffe, 0xe12f_ff33, 0x0b00_0001].into_iter().all(is_call));
    assert!(![0xeaff_fffe, 0xe1a0_0000].into_iter().any(is_call));
}
