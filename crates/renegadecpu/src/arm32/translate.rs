// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/translate.rs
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


//! Turns a block of ARM or Thumb into ARM64.

use super::op::{By, Data, Decoded, Op, Source, ALL, ALWAYS};
use super::words::{self, Bits, ZR};
use super::{arm, place, thumb, thumb2, INSIDE};
use crate::decode::{self, Inst, Shift};
use crate::mem::{Fault, Memory};

/// An ARM64 instruction. Jumps go further than ARM64 can say, so those have no word.
#[derive(Clone, Copy, Debug)]
pub struct Micro {
    pub inst: Inst,
    pub word: u32,
}

/// Registers for what is in between. The translation of one instruction expects nothing from that of another.
pub(super) const T0: u8 = 16;
pub(super) const T1: u8 = 17;
pub(super) const T2: u8 = 18;
pub(super) const T3: u8 = 19;
pub(super) const T4: u8 = 20;
/// Only for the program counter as an operand.
const HERE: u8 = 21;
const CHOSEN: u8 = 22;

const PC: u8 = 15;
const MAX_GUEST: usize = 32;
/// Room for whatever one instruction can become is left behind this.
const MAX_MICROS: usize = (1 << INSIDE) / 4 - 200;

/// One instruction of the guest.
#[derive(Clone, Copy, Debug)]
pub(super) struct Guest {
    pub at: u32,
    pub decoded: Decoded,
    /// The flags that somebody may still look at after it.
    pub live: u8,
}

fn halfword(mem: &Memory, at: u32) -> Result<u32, Fault> {
    mem.read(at as u64).map(|b| u16::from_le_bytes(b) as u32)
}

/// Reads one instruction. `it` is what an earlier IT left.
fn read(mem: &Memory, at: u32, is_thumb: bool, it: &mut u8) -> Result<Decoded, Fault> {
    if !is_thumb {
        return mem.read(at as u64).map(|b| arm::decode(u32::from_le_bytes(b), at));
    }
    let first = halfword(mem, at)?;
    let mut decoded = if first >> 11 > 0x1c {
        thumb2::decode(first << 16 | halfword(mem, at.wrapping_add(2))?, at)
    } else {
        thumb::decode(first, at, *it != 0)
    };
    if *it != 0 {
        decoded.cond = (*it >> 4).min(ALWAYS);
        *it = if *it & 7 == 0 { 0 } else { *it & 0xe0 | *it << 1 & 0x1f };
    } else if let Op::IfThen(state) = decoded.op {
        *it = state;
    }
    Ok(decoded)
}

/// The flags that code at `target` may look at. Gives up after a few instructions.
fn wanted(mem: &Memory, target: u32) -> u8 {
    const LOOK: usize = 8;
    let (mut at, mut it, mut left, mut found) = (target & !1, 0, ALL, 0);
    for _ in 0..LOOK {
        let Ok(decoded) = read(mem, at, target & 1 != 0, &mut it) else { return found | left };
        let (read, written) = decoded.flags();
        found |= read & left;
        left &= !written;
        if left == 0 {
            return found;
        }
        at = at.wrapping_add(decoded.size as u32);
    }
    found | left
}

/// The instructions of a block: up to one that surely goes elsewhere.
fn guests(mem: &Memory, block: u32) -> Result<Vec<Guest>, Fault> {
    let is_thumb = block & 1 != 0;
    let (mut at, mut it, mut list) = (block & !1, 0, Vec::with_capacity(MAX_GUEST));
    while list.len() < MAX_GUEST || it != 0 {
        let decoded = match read(mem, at, is_thumb, &mut it) {
            Ok(decoded) => decoded,
            Err(fault) if list.is_empty() => return Err(fault),
            Err(_) => break,
        };
        list.push(Guest { at, decoded, live: ALL });
        at = at.wrapping_add(decoded.size as u32);
        if decoded.ends() && it == 0 {
            break;
        }
    }
    // What is still looked at, from the end to the start.
    let mut live = match list.last() {
        Some(last) if last.decoded.ends() => 0,
        _ => wanted(mem, at | is_thumb as u32),
    };
    for guest in list.iter_mut().rev() {
        guest.live = live;
        let (mut read, written) = guest.decoded.flags();
        if let Op::Branch { target, .. } | Op::BranchZero { target, .. } = guest.decoded.op {
            let cond = guest.decoded.cond;
            read = wanted(mem, target) | if cond < ALWAYS { super::op::flags_of(cond) } else { 0 };
        }
        live = live & !written | read;
    }
    Ok(list)
}

impl Decoded {
    /// Whether nothing after it runs for sure.
    fn ends(&self) -> bool {
        let goes = match self.op {
            Op::Branch { .. } | Op::BranchReg { .. } | Op::Table { .. } | Op::Undefined | Op::Breakpoint(_) => true,
            Op::Data { op, rd, .. } => rd == PC && op.has_result(),
            Op::Memory { way, rt, .. } => rt == PC && way != words::Way::Store,
            Op::Many { load, list, .. } => load && list >> 15 != 0,
            _ => false,
        };
        goes && self.cond >= ALWAYS
    }

    /// Whether it can be done on the side, and only its result be dropped.
    fn is_choice(&self) -> bool {
        matches!(self.op, Op::Data { op, set: false, rd, .. } if rd != PC && op.has_result())
            || matches!(self.op, Op::MoveHalf { .. })
    }
}

pub(super) struct Builder {
    pub out: Vec<Micro>,
    block: u32,
    /// The instruction that is translated now.
    pub guest: Guest,
    /// Whether the flags are still those of the last floating point comparison.
    pub compared: bool,
}

/// The ARM64 for the block at `address`, whose lowest bit is set for Thumb.
pub fn block(mem: &Memory, address: u32) -> Result<Vec<Micro>, Fault> {
    let list = guests(mem, address)?;
    let mut b = Builder { out: Vec::with_capacity(list.len() * 3), block: address, guest: list[0], compared: false };
    let mut i = 0;
    let mut next = address;
    while i < list.len() && b.out.len() < MAX_MICROS {
        let cond = list[i].decoded.cond;
        // All that have the same condition, as long as they leave the flags alone.
        let mut end = i + 1;
        while cond < ALWAYS
            && end < list.len()
            && end - i < 8
            && list[end].decoded.cond == cond
            && list[end - 1].decoded.keeps_flags()
            && !list[end - 1].decoded.is_jump()
        {
            end += 1;
        }
        let group = &list[i..end];
        if cond >= ALWAYS || group[0].decoded.is_jump() && matches!(group[0].decoded.op, Op::Branch { link: false, .. }) {
            b.guest = group[0];
            b.one(cond);
        } else if group.len() <= 3 && group.iter().all(|g| g.decoded.is_choice()) {
            for guest in group {
                b.guest = *guest;
                b.choose(cond);
            }
        } else {
            let skip = b.out.len();
            b.push(Inst::Nop);
            for guest in group {
                b.guest = *guest;
                b.one(ALWAYS);
            }
            b.land(skip, |offset| Inst::BranchCond { cond: cond ^ 1, offset });
            b.compared = false;
        }
        i = end;
        let last = list[end - 1];
        next = last.at.wrapping_add(last.decoded.size as u32) | address & 1;
    }
    b.jump(next);
    Ok(b.out)
}

impl Decoded {
    fn is_jump(&self) -> bool {
        matches!(self.op, Op::Branch { .. } | Op::BranchReg { .. } | Op::BranchZero { .. } | Op::Table { .. })
    }

    /// Whether the condition of the next instruction gets the same answer.
    fn keeps_flags(&self) -> bool {
        let sets = match self.op {
            Op::Data { set, .. } | Op::Mul { set, .. } | Op::MulLong { set, .. } => set,
            Op::WriteStatus { .. } | Op::WriteStatusImm { .. } => true,
            Op::Float(w) => w & 0x0fff_ffff == 0x0ef1_fa10,
            _ => false,
        };
        !sets
    }
}

impl Builder {
    pub fn w(&mut self, word: u32) {
        self.out.push(Micro { inst: decode::decode(word), word });
    }

    pub fn push(&mut self, inst: Inst) {
        self.out.push(Micro { inst, word: words::NOP });
    }

    /// Turns the instruction at `from` into a jump to what comes next.
    pub fn land(&mut self, from: usize, make: impl FnOnce(i64) -> Inst) {
        let offset = (self.out.len() - from) as i64 * 4;
        self.out[from] = Micro { inst: make(offset), word: words::NOP };
    }

    pub fn undefined(&mut self) {
        self.w(words::UNDEFINED);
    }

    pub fn is_thumb(&self) -> bool {
        self.block & 1 != 0
    }

    /// What the program counter reads as.
    pub fn here(&self) -> u32 {
        self.guest.at.wrapping_add(if self.is_thumb() { 4 } else { 8 })
    }

    /// Where the guest goes on, as register 14 has it.
    fn after(&self) -> u32 {
        self.guest.at.wrapping_add(self.guest.decoded.size as u32) | self.block & 1
    }

    /// How far it is to another block from the next instruction that is added.
    fn distance(&self, target: u32) -> i64 {
        let here = ((self.block as u64) << INSIDE) + self.out.len() as u64 * 4;
        place(target).wrapping_sub(here) as i64
    }

    pub fn jump(&mut self, target: u32) {
        let offset = self.distance(target);
        self.push(Inst::Branch { link: false, offset });
    }

    /// Goes to the address in a register. Its lowest bit says whether there is Thumb code.
    pub fn jump_reg(&mut self, reg: u8) {
        self.w(words::shift_left(true, T1, reg, INSIDE as u8));
        self.w(0xd61f_0000 | (T1 as u32) << 5);
    }

    pub fn constant(&mut self, rd: u8, v: u32) {
        let (low, high) = (v as u16, (v >> 16) as u16);
        if high == 0 {
            self.w(words::movz(rd, low, false));
        } else if low == 0 {
            self.w(words::movz(rd, high, true));
        } else if high == 0xffff {
            self.w(words::movn(rd, !low));
        } else if let Some(word) = words::logic_imm(Bits::Orr, rd, ZR, v) {
            self.w(word);
        } else {
            self.w(words::movz(rd, low, false));
            self.w(words::movk(rd, high, true));
        }
    }

    /// A register to read from, which is another one for the program counter.
    pub fn reg(&mut self, r: u8) -> u8 {
        if r != PC {
            return r;
        }
        let here = self.here();
        self.constant(HERE, here);
        HERE
    }

    /// Adds a number, which wraps around at 32 bits.
    pub fn add_const(&mut self, rd: u8, rn: u8, v: u32) {
        let minus = v.wrapping_neg();
        if v == 0 {
            if rd != rn {
                self.w(words::mov(rd, rn));
            }
        } else if words::is_add_imm(v) {
            self.w(words::add_imm(false, false, false, rd, rn, v));
        } else if words::is_add_imm(minus) {
            self.w(words::add_imm(false, true, false, rd, rn, minus));
        } else {
            self.constant(T4, v);
            self.w(words::add(false, false, false, rd, rn, T4, Shift::Lsl, 0));
        }
    }

    /// A register shifted by a number, in `rd` or as it is.
    pub fn shifted(&mut self, rd: u8, rm: u8, by: By) -> u8 {
        let rm = self.reg(rm);
        match by {
            By::Nothing => return rm,
            By::Amount(Shift::Lsl, n) => self.w(words::shift_left(false, rd, rm, n)),
            By::Amount(Shift::Lsr, 32) => self.w(words::movz(rd, 0, false)),
            By::Amount(Shift::Lsr, n) => self.w(words::shift_right(false, false, rd, rm, n)),
            By::Amount(Shift::Asr, n) => self.w(words::shift_right(false, true, rd, rm, n.min(31))),
            By::Amount(Shift::Ror, n) => self.w(words::extract(rd, rm, rm, n)),
            By::Extend => {
                self.carry_bit(rd);
                self.w(words::extract(rd, rd, rm, 1));
            }
        }
        rd
    }

    /// Does the instruction, and takes its result if the condition holds.
    fn choose(&mut self, cond: u8) {
        match self.guest.decoded.op {
            Op::Data { op, rd, rn, source, .. } => {
                self.data(op, false, CHOSEN, rn, source);
                self.w(words::select(rd, CHOSEN, rd, cond));
            }
            Op::MoveHalf { rd, imm, top } => {
                if top {
                    self.w(words::mov(CHOSEN, rd));
                    self.w(words::movk(CHOSEN, imm, true));
                } else {
                    self.w(words::movz(CHOSEN, imm, false));
                }
                self.w(words::select(rd, CHOSEN, rd, cond));
            }
            _ => unreachable!(),
        }
    }

    fn data(&mut self, op: Data, set: bool, rd: u8, rn: u8, source: Source) {
        if op.is_logic() {
            self.logic(op, set, rd, rn, source);
        } else {
            self.sum(op, set, rd, rn, source);
        }
    }

    /// Translates the current instruction. Its condition holds already, unless it is a jump.
    fn one(&mut self, cond: u8) {
        let op = self.guest.decoded.op;
        let compared = std::mem::take(&mut self.compared);
        match op {
            Op::Data { op, set, rd, rn, source } if rd == PC && op.has_result() => {
                self.data(op, set, T0, rn, source);
                if self.is_thumb() {
                    // These stay in Thumb.
                    self.w(words::logic_imm(Bits::Orr, T0, T0, 1).unwrap());
                }
                self.jump_reg(T0);
            }
            Op::Data { op, set, rd, rn, source } => self.data(op, set, rd, rn, source),
            Op::MoveHalf { rd, imm, top } => self.w(if top { words::movk(rd, imm, true) } else { words::movz(rd, imm, false) }),
            Op::Address { rd, value } => self.constant(rd, value),

            Op::Branch { link, target } => {
                if link {
                    let after = self.after();
                    self.constant(14, after);
                }
                // ARM branches have no bit for Thumb in their target, and never need it.
                let offset = self.distance(target);
                if cond >= ALWAYS {
                    self.push(Inst::Branch { link: false, offset });
                } else {
                    self.push(Inst::BranchCond { cond, offset });
                }
            }
            Op::BranchReg { link, rm } => {
                let mut rm = self.reg(rm);
                if link {
                    if rm == 14 {
                        self.w(words::mov(T0, rm));
                        rm = T0;
                    }
                    let after = self.after();
                    self.constant(14, after);
                }
                self.jump_reg(rm);
            }
            Op::BranchZero { nonzero, rn, target } => {
                let offset = self.distance(target);
                self.push(Inst::BranchZero { wide: false, nonzero, rt: rn, offset });
            }
            Op::Table { half, rn, rm } => self.table(half, rn, rm),

            Op::Supervisor(n) => self.w(words::supervisor(n as u16)),
            Op::Breakpoint(n) => self.w(words::breakpoint(n)),
            Op::Nop | Op::IfThen(_) => self.compared = compared,
            Op::Barrier => self.w(words::BARRIER),
            Op::ClearExclusive => self.w(words::CLEAR_EXCLUSIVE),
            Op::Undefined => self.undefined(),
            Op::ReadStatus { .. }
            | Op::WriteStatus { .. }
            | Op::WriteStatusImm { .. }
            | Op::ReadSystem { .. }
            | Op::WriteSystem { .. }
            | Op::ReadCounter { .. } => self.status(op),

            Op::Memory { .. } | Op::Two { .. } | Op::Many { .. } => self.memory(op),
            Op::LoadExclusive { .. } | Op::StoreExclusive { .. } | Op::StoreRelease { .. } => self.exclusive(op),

            Op::Float(w) => {
                self.compared = compared;
                self.float(w);
            }
            Op::Vector(w) => self.vector(w),
            Op::Elements(w) => self.elements(w),

            Op::Saturate { .. } | Op::SaturateTwo { .. } | Op::AddSaturated { .. } => self.saturate(op),
            Op::Parallel { .. } | Op::SelectBytes { .. } | Op::Differences { .. } => self.w(super::rare::word(op)),
            _ => {
                let _ = self.multiply(op) || self.fields(op);
            }
        }
    }
}
