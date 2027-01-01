// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/mod.rs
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


//! 32-bit ARM code, as ARM and as Thumb.
//!
//! Nothing runs it as it is. Each block is turned into ARM64 instructions, which the interpreter and the JITs already
//! know. R0 to R14 are X0 to X14 with the upper half zero, X15 has the flags of floating point comparisons, and X16 and
//! up are free for the translation. Q0 to Q15 are V0 to V15, and the rest of those are free as well.
//!
//! As one instruction can become several, the program counter says more than where the guest is: its lowest 12 bits
//! count the bytes of ARM64 since the start of the block, and those above are the address of the block, with the lowest
//! bit set for Thumb. So every place in the translation has its own address, and the rest of Renegade needs to know
//! nothing else about it.

mod arm;
mod elements;
mod flags;
mod memory;
mod multiply;
mod op;
mod rare;
mod real;
mod saturate;
mod thumb;
mod thumb2;
mod transfer;
mod translate;
mod vector;
mod vector_misc;
mod words;

use crate::decode::Inst;
use crate::mem::{Fault, Memory};
use crate::{Cpu, Stop};

pub(crate) use rare::execute as execute_rare;
pub use translate::Micro;

/// Bits of a program counter that count within a translated block.
pub const INSIDE: u32 = 12;

/// The program counter for a guest address, whose lowest bit says whether there is Thumb code.
pub fn place(address: u32) -> u64 {
    // ARM code is aligned, and addresses that are not belong to no instruction.
    let address = if address & 1 != 0 { address } else { address & !3 };
    (address as u64) << INSIDE
}

/// The guest address of the block that a program counter is in.
pub fn address(pc: u64) -> u32 {
    (pc >> INSIDE) as u32 & !1
}

/// Translated blocks that were looked at last.
pub struct Reader<'a> {
    mem: &'a Memory,
    blocks: Vec<(u32, Vec<Micro>)>,
}

impl<'a> Reader<'a> {
    pub fn new(mem: &'a Memory) -> Reader<'a> {
        Reader { mem, blocks: Vec::new() }
    }

    /// The instruction at a program counter, or why there is none.
    pub fn at(&mut self, pc: u64) -> Result<Micro, Fault> {
        const KEPT: usize = 16;
        let (block, inside) = ((pc >> INSIDE) as u32, (pc as usize & ((1 << INSIDE) - 1)) / 4);
        let found = match self.blocks.iter().position(|(at, _)| *at == block) {
            Some(found) => found,
            None => {
                let new = translate::block(self.mem, block)?;
                if self.blocks.len() == KEPT {
                    self.blocks.remove(0);
                }
                self.blocks.push((block, new));
                self.blocks.len() - 1
            }
        };
        let none = Micro { inst: Inst::Undefined(words::UNDEFINED), word: words::UNDEFINED };
        Ok(self.blocks[found].1.get(inside).copied().unwrap_or(none))
    }
}

/// Runs up to `limit` instructions of the translation. `None` means that the limit was reached.
pub fn run(cpu: &mut Cpu, mem: &Memory, limit: u64) -> Option<Stop> {
    let mut version = mem.code_version();
    let mut reader = Reader::new(mem);
    for _ in 0..limit {
        if version != mem.code_version() {
            version = mem.code_version();
            reader = Reader::new(mem);
        }
        let micro = match reader.at(cpu.pc) {
            Ok(micro) => micro,
            Err(fault) => return Some(Stop::Fault(fault)),
        };
        if let Err(stop) = crate::interp::execute(cpu, mem, micro.inst) {
            return Some(stop);
        }
    }
    None
}
