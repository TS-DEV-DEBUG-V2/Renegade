// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/ordered.rs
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

//! What makes accesses of several cores happen in an order that all of them agree on.

use super::asm::RSP;
use super::emit::{Block, HostFlags};
use crate::decode::{Addr, Inst};

pub(super) const LOCK: u8 = 0xf0;

impl Block {
    /// Barriers, and stores that are one. `false` if it is something else.
    pub(super) fn ordered(&mut self, inst: &Inst, word: u32, pc: u64) -> bool {
        match *inst {
            Inst::Barrier => self.barrier(),
            Inst::StoreRelease { size, rt, rn } => {
                // If this takes the slow path, the interpreter does the second barrier, which is one too many.
                let plain = Inst::Store { size, vector: false, rt, rn, addr: Addr::Offset(0) };
                if !self.memory(&plain, word, pc) {
                    return false;
                }
                self.barrier();
            }
            _ => return false,
        }
        self.flags = HostFlags::Unknown;
        true
    }

    /// Changes nothing on the stack, but waits for all writes. This is quicker than `mfence`.
    fn barrier(&mut self) {
        self.a.byte(LOCK);
        self.a.rm(false, &[0x83], 1, RSP, 0);
        self.a.byte(0);
    }

    /// Writes `new` if what is there is still what RAX has, and sets the host's zero flag if so.
    pub(super) fn compare_exchange(&mut self, size: u8, new: u8, at: (u8, u8, u8, i32)) {
        self.a.byte(LOCK);
        if size == 1 {
            self.a.byte(0x66);
        }
        self.a.rx(size == 3, if size == 0 { &[0x0f, 0xb0] } else { &[0x0f, 0xb1] }, new, at);
    }
}
