// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/loops.rs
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

//! Loops that are one block: the block ends with a branch to its own start. Their registers stay in the host's from one
//! round to the next, instead of going through memory each time.

use super::asm::{cc, Alu, Jump, RAX, RBX};
use super::emit::{Block, Cached, HostFlags, Step, BUDGET, POOL};
use super::NO_GUEST;
use crate::decode::Inst;

/// The guest registers of a block, by bits.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct Used {
    pub any: u32,
    pub written: u32,
    /// Instructions that are run by the interpreter forget all registers.
    pub forgets: bool,
}

/// Where the rounds of a loop start, and the registers that are there.
#[derive(Clone, Copy)]
pub(super) struct Head {
    at: u64,
    guests: Cached,
    written: u32,
}

/// A loop that has to pause, as the guest's other threads want their turn.
pub(super) struct Pause {
    jump: Jump,
    save: Cached,
}

/// Whether the last instruction can go back to the first one.
pub(super) fn is_loop(steps: &[Step], pc: u64) -> bool {
    let Some(last) = steps.last() else { return false };
    let (Inst::Branch { offset, link: false }
    | Inst::BranchCond { offset, .. }
    | Inst::BranchZero { offset, .. }
    | Inst::BranchBit { offset, .. }) = last.inst
    else {
        return false;
    };
    last.pc.wrapping_add(offset as u64) == pc
}

/// Whether an instruction leaves the host's flags alone. Has to say the same as what the compiler does with it.
pub(super) fn keeps_flags(inst: &Inst) -> bool {
    use crate::decode::{Field, Logic, Operand, Shift, Wide};
    match *inst {
        Inst::Nop | Inst::Adr { .. } | Inst::MoveWide { kind: Wide::Zero | Wide::Neg, .. } => true,
        Inst::AddSub { set: false, sub, sp, rd, rn, op, .. } => match op {
            Operand::Imm(v) => v <= i32::MAX as u64 && rd != 31 && rn != 31,
            _ if sub || rd == 31 && !sp || rn == 31 && !sp => false,
            Operand::Shifted { rm, shift: Shift::Lsl, amount } => amount <= 3 && rm != 31,
            Operand::Extended { rm, option, amount } => option & 3 == 3 && amount <= 3 && rm != 31,
            _ => false,
        },
        Inst::Logic { set: false, kind: Logic::Orr, rn: 31, invert: false, op, .. } => {
            matches!(op, Operand::Shifted { rm, amount: 0, .. } if rm != 31)
        }
        Inst::Bitfield { wide, kind, rd, rn, immr: 0, imms } => {
            let is_extension = match kind {
                Field::Unsigned => matches!(imms, 7 | 15),
                Field::Signed => matches!(imms, 7 | 15) || wide && imms == 31,
                _ => false,
            };
            is_extension && rd != 31 && rn != 31
        }
        _ => false,
    }
}

impl Block {
    /// Loads everything that the loop uses before its first round. `None` if that is more than the host has room for.
    pub(super) fn start_loop(&mut self, used: Used) -> Option<Head> {
        if used.forgets || used.any.count_ones() as usize > POOL.len() {
            return None;
        }
        for guest in (0..32).filter(|g| used.any >> g & 1 != 0) {
            self.now += 1;
            self.host(guest, true);
            // Later rounds start with what earlier ones changed.
            if used.written >> guest & 1 != 0 {
                self.mark_dirty(guest);
            }
        }
        Some(Head { at: self.a.here(), guests: self.cached(false), written: used.written })
    }

    /// Whether everything is where the next round expects it.
    fn fits(&self, head: &Head) -> bool {
        let written = |guest: u8| guest == NO_GUEST || head.written >> guest & 1 != 0;
        self.cached(false) == head.guests && self.cached(true).into_iter().all(written)
    }

    /// Ends the block with a jump back to its start if `cond` holds, and returns the other way out. `None` if this cannot
    /// be done.
    /// Nothing may have been written back yet, and the host's flags have to be those of the condition.
    pub(super) fn next_round(&mut self, head: Option<Head>, cond: Option<u8>, count: i32) -> Option<Option<Jump>> {
        let head = head.filter(|h| self.fits(h))?;
        let done = cond.map(|cond| self.a.jump_if(cond ^ 1));
        self.a.alu_mem_imm(Alu::Sub, RBX, BUDGET, count);
        let pause = self.a.jump_if(cc::S);
        self.a.jump_to(head.at);
        let save = self.cached(true);
        self.pauses.push(Pause { jump: pause, save });
        self.flags = HostFlags::Unknown;
        Some(done)
    }

    pub(super) fn emit_pauses(&mut self, pc: u64, count: i32) {
        for pause in std::mem::take(&mut self.pauses) {
            self.a.land(pause.jump);
            self.write_back(pause.save);
            self.a.alu_mem_imm(Alu::Add, RBX, BUDGET, count);
            self.a.mov_imm(RAX, pc);
            self.leave_at_rax();
        }
    }
}
