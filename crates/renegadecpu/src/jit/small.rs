// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/small.rs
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


//! What blocks of 32-bit code need: where their instructions come from, and the flags as a number, which their
//! translation uses to keep them.

use super::asm::{Alu, RAX, RBX};
use super::emit::{Block, HostFlags, FLAG_N};
use crate::arm32::{Reader, INSIDE};
use crate::decode::{decode, Inst};
use crate::interp::NZCV;
use crate::mem::Memory;

/// Reads the instructions of a program of either kind.
pub(super) enum Source<'a> {
    Large(&'a Memory),
    Small(Reader<'a>),
}

impl Source<'_> {
    pub fn new(mem: &Memory, is_32: bool) -> Source<'_> {
        if is_32 { Source::Small(Reader::new(mem)) } else { Source::Large(mem) }
    }

    /// `None` if the guest cannot read it.
    pub fn at(&mut self, pc: u64) -> Option<(Inst, u32)> {
        match self {
            Source::Large(mem) => {
                let word = u32::from_le_bytes(mem.read(pc).ok()?);
                Some((decode(word), word))
            }
            Source::Small(reader) => reader.at(pc).ok().map(|micro| (micro.inst, micro.word)),
        }
    }
}

/// Lowest bit of a program counter that tells places for the table of jumps apart.
pub(super) fn place_shift(is_32: bool) -> u8 {
    // Halfwords of the guest. Few jumps go into the middle of a translation.
    if is_32 { INSIDE as u8 + 1 } else { 2 }
}

impl Block {
    /// Emits moves between the flags and a register. `false` if it is something else.
    pub(super) fn status(&mut self, inst: &Inst) -> bool {
        match *inst {
            Inst::ReadSystem { reg: NZCV, rt } if rt != 31 => {
                self.a.rm(false, &[0x8b], RAX, RBX, FLAG_N);
                // Each flag has a byte of its own. This brings all of them to the top at once.
                self.multiply(0x8040_2010);
                self.a.alu_imm(false, Alu::And, RAX, 0xf000_0000u32 as i32);
                self.set(rt, RAX, false);
            }
            Inst::WriteSystem { reg: NZCV, rt } if rt != 31 => {
                self.get(RAX, rt, false);
                self.a.shift_imm(false, 5, RAX, 28);
                // And this the other way around, except for N, which is in the lowest byte.
                self.a.mov(false, super::asm::RCX, RAX);
                self.multiply(1 << 24 | 1 << 15 | 1 << 6);
                self.a.alu_imm(false, Alu::And, RAX, 0x0101_0100);
                self.a.shift_imm(false, 5, super::asm::RCX, 3);
                self.a.alu(false, Alu::Or, RAX, super::asm::RCX);
                self.a.rm(false, &[0x89], RAX, RBX, FLAG_N);
                self.flags_written();
            }
            _ => return false,
        }
        self.flags = HostFlags::Unknown;
        true
    }

    fn multiply(&mut self, by: u32) {
        self.a.rr(false, &[0x69], RAX, RAX);
        by.to_le_bytes().into_iter().for_each(|byte| self.a.byte(byte));
    }
}
