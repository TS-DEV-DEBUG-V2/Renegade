// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/flags.rs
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


//! Sums and logic, and the flags that come from them. Flags that nobody looks at are not made.

use super::op::{By, Data, Op, Source, C, N, V, Z};
use super::translate::{Builder, T0, T1, T2, T3, T4};
use super::words::{self, Bits, Field, ZR};
use crate::decode::Shift;
use crate::interp::{CNTFRQ, CNTPCT, NZCV, TPIDR, TPIDRRO};

/// The carry that a shift leaves.
#[derive(Clone, Copy)]
enum Carry {
    Kept,
    Known(bool),
    /// A bit of a register.
    Bit(u8, u8),
}

impl Builder {
    /// 1 if the carry is set.
    pub fn carry_bit(&mut self, rd: u8) {
        // CSINC of zero with the opposite condition.
        self.w(0x1a9f_37e0 | rd as u32);
    }

    /// Whether flags that the current instruction does not write have to survive it.
    pub fn flags_are_live(&self) -> bool {
        self.guest.live != 0
    }

    /// Runs something that changes the flags of ARM64, and puts them back if the guest still wants them.
    pub fn keeping_flags(&mut self, work: impl FnOnce(&mut Builder)) {
        const KEPT: u8 = 23;
        let live = self.flags_are_live();
        if live {
            self.w(words::read_system(KEPT, NZCV));
        }
        work(self);
        if live {
            self.w(words::write_system(NZCV, KEPT));
        }
    }

    /// Sets N and Z for a result, and C for a carry. The others stay.
    pub fn flags_for(&mut self, result: u8, wide: bool, has_carry: bool, carry: u8) {
        let live = self.guest.live;
        let test = words::logic(wide, Bits::Ands, false, ZR, result, result, Shift::Lsl, 0);
        let kept = live & if has_carry { V } else { C | V };
        if kept == 0 && (!has_carry || live & C == 0) {
            if live & (N | Z) != 0 {
                self.w(test);
            }
            return;
        }
        let (all, new) = (T2, T3);
        if kept != 0 || live & C == 0 {
            self.w(words::read_system(all, NZCV));
        } else {
            self.w(words::movz(all, 0, false));
        }
        if has_carry {
            self.w(words::insert(false, all, carry, 29, 1));
        }
        if live & (N | Z) != 0 {
            self.w(test);
            self.w(words::read_system(new, NZCV));
            self.w(words::shift_right(false, false, new, new, 30));
            self.w(words::insert(false, all, new, 30, 2));
        }
        self.w(words::write_system(NZCV, all));
    }

    /// An operand that is shifted by a register, and its carry as the lowest bit of `T3` if it is wanted.
    fn shifted_by_reg(&mut self, rm: u8, kind: Shift, rs: u8, wants_carry: bool) -> (u8, Carry) {
        let (rm, rs) = (self.reg(rm), self.reg(rs));
        // The lowest byte counts, and ARM64 only looks at six bits of it. Anything above those shifts everything out.
        if kind == Shift::Ror {
            self.w(0x1ac0_2c00 | (rs as u32) << 16 | (rm as u32) << 5 | T0 as u32);
        } else {
            self.w(words::take(false, false, T1, rs, 6, 2));
            self.w(words::add(false, true, false, T1, ZR, T1, Shift::Lsl, 0));
            self.w(words::logic(false, Bits::Orr, false, T1, T1, rs, Shift::Lsl, 0));
            let (op, from) = match kind {
                Shift::Lsl => (0x9ac0_2000, rm),
                Shift::Lsr => (0x9ac0_2400, rm),
                _ => {
                    self.w(words::take(true, true, T2, rm, 0, 32));
                    (0x9ac0_2800, T2)
                }
            };
            self.w(op | (T1 as u32) << 16 | (from as u32) << 5 | T0 as u32);
            if wants_carry {
                if kind == Shift::Lsl {
                    self.w(words::shift_right(true, false, T3, T0, 32));
                } else {
                    // With one bit more at the end, the last one that goes out is still there.
                    self.w(words::shift_left(true, T3, from, 1));
                    self.w(op | (T1 as u32) << 16 | (T3 as u32) << 5 | T3 as u32);
                }
            }
        }
        if !wants_carry {
            return (T0, Carry::Kept);
        }
        if kind == Shift::Ror {
            self.w(words::shift_right(false, false, T3, T0, 31));
        }
        // Without a shift the carry stays what it was.
        self.w(words::take(false, false, T4, rs, 0, 8));
        let skip = self.out.len();
        self.push(crate::decode::Inst::Nop);
        self.carry_bit(T3);
        self.land(skip, |offset| crate::decode::Inst::BranchZero { wide: false, nonzero: true, rt: T4, offset });
        (T0, Carry::Bit(T3, 0))
    }

    /// The carry of a shift by a number.
    fn carry_of(&mut self, rm: u8, by: By) -> Carry {
        let rm = match by {
            By::Nothing => return Carry::Kept,
            _ => self.reg(rm),
        };
        match by {
            By::Amount(Shift::Lsl, n) => Carry::Bit(rm, 32 - n),
            By::Amount(_, n) => Carry::Bit(rm, n - 1),
            _ => Carry::Bit(rm, 0),
        }
    }

    pub(super) fn logic(&mut self, op: Data, set: bool, rd: u8, rn: u8, source: Source) {
        let set = set && self.guest.live & (N | Z | if source.has_carry() { C } else { 0 }) != 0;
        if !set && !op.has_result() {
            return;
        }
        let wants_carry = set && self.guest.live & C != 0;
        let mut carry = Carry::Kept;
        // The carry has to be taken before the result goes where the operand was.
        let (rm, kind, amount) = match source {
            Source::Imm(v, c) => {
                if wants_carry {
                    carry = c.map_or(Carry::Kept, Carry::Known);
                }
                if !set && self.logic_const(op, rd, rn, v) {
                    return;
                }
                self.constant(T0, v);
                (T0, Shift::Lsl, 0)
            }
            Source::Reg(rm, by) => {
                if wants_carry {
                    carry = self.carry_of(rm, by);
                    if let Carry::Bit(reg, bit) = carry {
                        self.w(words::take(false, false, T3, reg, bit, 1));
                        carry = Carry::Bit(T3, 0);
                    }
                }
                match by {
                    By::Amount(kind, n) if n < 32 => (self.reg(rm), kind, n),
                    _ => (self.shifted(T0, rm, by), Shift::Lsl, 0),
                }
            }
            Source::Shifted(rm, kind, rs) => {
                let (reg, c) = self.shifted_by_reg(rm, kind, rs, wants_carry);
                carry = c;
                (reg, Shift::Lsl, 0)
            }
        };
        let (kind64, invert, first) = match op {
            Data::And | Data::Tst => (Bits::And, false, rn),
            Data::Bic => (Bits::And, true, rn),
            Data::Eor | Data::Teq => (Bits::Eor, false, rn),
            Data::Orr => (Bits::Orr, false, rn),
            Data::Orn => (Bits::Orr, true, rn),
            Data::Mvn => (Bits::Orr, true, ZR),
            _ => (Bits::Orr, false, ZR),
        };
        let first = if first == ZR { ZR } else { self.reg(first) };
        let result = if op.has_result() { rd } else { T0 };
        // ARM64 sets the flags of these by itself, with no carry.
        let plain = self.guest.live & V == 0 && (!wants_carry || matches!(carry, Carry::Known(false)));
        if set && plain && kind64 == Bits::And {
            let rd = if op.has_result() { rd } else { ZR };
            self.w(words::logic(false, Bits::Ands, invert, rd, first, rm, kind, amount));
            return;
        }
        self.w(words::logic(false, kind64, invert, result, first, rm, kind, amount));
        if set {
            match carry {
                Carry::Kept => self.flags_for(result, false, false, 0),
                Carry::Known(c) => {
                    self.w(words::movz(T3, c as u16, false));
                    self.w(words::mov(T4, T3));
                    self.flags_for(result, false, true, T4);
                }
                Carry::Bit(reg, _) => {
                    self.w(words::mov(T4, reg));
                    self.flags_for(result, false, true, T4);
                }
            }
        }
    }

    /// Logic with a number and without flags, if there is a short way.
    fn logic_const(&mut self, op: Data, rd: u8, rn: u8, v: u32) -> bool {
        let (kind, v) = match op {
            Data::Mov => {
                self.constant(rd, v);
                return true;
            }
            Data::Mvn => {
                self.constant(rd, !v);
                return true;
            }
            Data::And => (Bits::And, v),
            Data::Bic => (Bits::And, !v),
            Data::Orr => (Bits::Orr, v),
            Data::Orn => (Bits::Orr, !v),
            _ => (Bits::Eor, v),
        };
        let rn = self.reg(rn);
        let word = words::logic_imm(kind, rd, rn, v);
        if let Some(word) = word {
            self.w(word);
        }
        word.is_some()
    }

    pub(super) fn sum(&mut self, op: Data, set: bool, rd: u8, rn: u8, source: Source) {
        let set = set && self.guest.live != 0;
        if !set && !op.has_result() {
            return;
        }
        let rn = self.reg(rn);
        let rd = if op.has_result() { rd } else { ZR };
        let sub = matches!(op, Data::Sub | Data::Cmp);
        if let (Source::Imm(v, _), true) = (source, sub || matches!(op, Data::Add | Data::Cmn)) {
            if words::is_add_imm(v) {
                return self.w(words::add_imm(false, sub, set, rd, rn, v));
            }
            if !set {
                return self.add_const(rd, rn, if sub { v.wrapping_neg() } else { v });
            }
        }
        // ARM64 can shift the second operand of sums, except around.
        let can_shift = matches!(op, Data::Add | Data::Sub | Data::Cmp | Data::Cmn);
        let (rm, kind, amount) = match source {
            Source::Imm(0, _) if matches!(op, Data::Rsb) => (ZR, Shift::Lsl, 0),
            Source::Imm(v, _) => {
                self.constant(T0, v);
                (T0, Shift::Lsl, 0)
            }
            Source::Reg(rm, By::Amount(kind, n)) if can_shift && n < 32 && kind != Shift::Ror => (self.reg(rm), kind, n),
            Source::Reg(rm, by) => (self.shifted(T0, rm, by), Shift::Lsl, 0),
            Source::Shifted(rm, kind, rs) => (self.shifted_by_reg(rm, kind, rs, false).0, Shift::Lsl, 0),
        };
        self.w(match op {
            Data::Adc => words::add_carry(false, set, rd, rn, rm),
            Data::Sbc => words::add_carry(true, set, rd, rn, rm),
            Data::Rsc => words::add_carry(true, set, rd, rm, rn),
            Data::Rsb => words::add(false, true, set, rd, rm, rn, Shift::Lsl, 0),
            _ => words::add(false, sub, set, rd, rn, rm, kind, amount),
        });
    }

    /// Registers of the system.
    pub(super) fn status(&mut self, op: Op) {
        const USER_MODE: u32 = 0x10;
        match op {
            Op::ReadStatus { rd } => {
                self.w(words::read_system(rd, NZCV));
                self.w(words::logic_imm(Bits::Orr, rd, rd, USER_MODE).unwrap());
            }
            Op::WriteStatus { rn, flags, bytes } => {
                if flags {
                    self.w(words::write_system(NZCV, rn));
                }
                if bytes {
                    self.w(super::rare::set_bytes(rn));
                }
            }
            Op::WriteStatusImm { value, flags, bytes } => {
                self.constant(T0, value);
                if flags {
                    self.w(words::write_system(NZCV, T0));
                }
                if bytes {
                    self.w(super::rare::set_bytes(T0));
                }
            }
            Op::ReadSystem { rt, name } => match name {
                [13, 0, 0, 2] => self.w(words::read_system(rt, TPIDR)),
                [13, 0, 0, 3] => self.w(words::read_system(rt, TPIDRRO)),
                [14, 0, 0, 0] => self.w(words::read_system(rt, CNTFRQ)),
                _ => self.undefined(),
            },
            Op::WriteSystem { rt, name } => match name {
                [13, 0, 0, 2] => self.w(words::write_system(TPIDR, rt)),
                // Barriers, as they were written before they had instructions of their own.
                [7, 0, 10, 4 | 5] | [7, 0, 5, 4] => self.w(words::BARRIER),
                _ => self.undefined(),
            },
            Op::ReadCounter { lo, hi } => {
                self.w(words::read_system(T0, CNTPCT));
                self.w(words::mov(lo, T0));
                self.w(words::shift_right(true, false, hi, T0, 32));
            }
            _ => unreachable!(),
        }
    }

    /// Everything about parts of registers.
    pub(super) fn fields(&mut self, op: Op) -> bool {
        match op {
            Op::Extend { signed, half, rd, rn, rm, turn } => {
                let width = if half { 16 } else { 8 };
                let to = if rn.is_some() { T0 } else { rd };
                if turn + width <= 32 {
                    self.w(words::take(false, signed, to, rm, turn, width));
                } else {
                    self.w(words::extract(T0, rm, rm, turn));
                    self.w(words::take(false, signed, to, T0, 0, width));
                }
                if let Some(rn) = rn {
                    self.w(words::add(false, false, false, rd, rn, T0, Shift::Lsl, 0));
                }
            }
            Op::ExtendTwo { signed, rd, rn, rm, turn } => {
                self.w(words::extract(T0, rm, rm, turn));
                self.w(words::take(false, signed, T1, T0, 16, 8));
                self.w(words::take(false, signed, T0, T0, 0, 8));
                if let Some(rn) = rn {
                    self.w(words::add(false, false, false, T0, T0, rn, Shift::Lsl, 0));
                    self.w(words::add(false, false, false, T1, T1, rn, Shift::Lsr, 16));
                }
                self.w(words::insert(false, T0, T1, 16, 16));
                self.w(words::mov(rd, T0));
            }
            Op::Field { signed, rd, rn, lsb, width } if lsb + width <= 32 => self.w(words::take(false, signed, rd, rn, lsb, width)),
            Op::Insert { rd, rn, lsb, width } => self.w(words::insert(false, rd, rn.unwrap_or(ZR), lsb, width)),
            Op::CountZeros { rd, rm } => self.w(words::unary(4, rd, rm)),
            Op::Reverse { rd, rm } => self.w(words::unary(2, rd, rm)),
            Op::ReverseHalves { rd, rm } => self.w(words::unary(1, rd, rm)),
            Op::ReverseBits { rd, rm } => self.w(words::unary(0, rd, rm)),
            Op::ReverseSigned { rd, rm } => {
                self.w(words::unary(1, T0, rm));
                self.w(words::bitfield(false, Field::Signed, rd, T0, 0, 15));
            }
            Op::Pack { rd, rn, rm, by, top } => {
                let rm = self.shifted(T0, rm, by);
                if top {
                    self.w(words::mov(T1, rn));
                    self.w(words::insert(false, T1, rm, 0, 16));
                } else {
                    self.w(words::mov(T1, rm));
                    self.w(words::insert(false, T1, rn, 0, 16));
                }
                self.w(words::mov(rd, T1));
            }
            Op::Crc { size, castagnoli, rd, rn, rm } => self.w(words::crc(size as u32, castagnoli, rd, rn, rm)),
            _ => {
                self.undefined();
                return false;
            }
        }
        true
    }
}
