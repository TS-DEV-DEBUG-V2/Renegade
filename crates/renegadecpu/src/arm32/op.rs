// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/op.rs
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


//! What 32-bit instructions do, no matter whether they came as ARM or as Thumb.

use super::words::{Index, Way};
use crate::decode::Shift;

/// Only the flags change for the last four.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Data { And, Eor, Sub, Rsb, Add, Adc, Sbc, Rsc, Orr, Mov, Bic, Mvn, Orn, Tst, Teq, Cmp, Cmn }

impl Data {
    pub fn has_result(self) -> bool {
        !matches!(self, Data::Tst | Data::Teq | Data::Cmp | Data::Cmn)
    }

    /// The flags come from the result and the shift, not from a sum.
    pub fn is_logic(self) -> bool {
        use Data::*;
        matches!(self, And | Eor | Orr | Mov | Bic | Mvn | Orn | Tst | Teq)
    }
}

/// A shift by a number. Right shifts go up to 32, and `Extend` takes one bit in from the carry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By { Nothing, Amount(Shift, u8), Extend }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// With the carry, if the number was turned to get it.
    Imm(u32, Option<bool>),
    Reg(u8, By),
    /// Shifted by the lowest byte of another register.
    Shifted(u8, Shift, u8),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Offset {
    Imm(i32),
    Reg { rm: u8, sub: bool, by: By },
}

/// The halves of registers that are multiplied: the lower or the upper ones.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Halves { pub n: bool, pub m: bool }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Data { op: Data, set: bool, rd: u8, rn: u8, source: Source },
    /// 16 bits of a register, or all with the rest zero.
    MoveHalf { rd: u8, imm: u16, top: bool },
    /// An address near the instruction.
    Address { rd: u8, value: u32 },

    Mul { set: bool, sub: bool, rd: u8, rn: u8, rm: u8, ra: Option<u8> },
    MulLong { signed: bool, set: bool, add: bool, lo: u8, hi: u8, rn: u8, rm: u8 },
    /// Adds both registers of the result.
    MulAddBoth { lo: u8, hi: u8, rn: u8, rm: u8 },
    MulHalves { rd: u8, rn: u8, rm: u8, ra: Option<u8>, halves: Halves },
    /// The upper 32 bits of 48.
    MulWordHalf { rd: u8, rn: u8, rm: u8, ra: Option<u8>, top: bool },
    MulHalvesLong { lo: u8, hi: u8, rn: u8, rm: u8, halves: Halves },
    /// The sum or difference of two products of halves. `swap` turns the halves of the second register around.
    MulDual { rd: u8, rn: u8, rm: u8, ra: Option<u8>, swap: bool, sub: bool },
    MulDualLong { lo: u8, hi: u8, rn: u8, rm: u8, swap: bool, sub: bool },
    MulTop { rd: u8, rn: u8, rm: u8, ra: Option<u8>, round: bool, sub: bool },
    Divide { signed: bool, rd: u8, rn: u8, rm: u8 },

    /// A byte or a half, turned to the right before. Added to `rn` if there is one.
    Extend { signed: bool, half: bool, rd: u8, rn: Option<u8>, rm: u8, turn: u8 },
    /// Two bytes at once.
    ExtendTwo { signed: bool, rd: u8, rn: Option<u8>, rm: u8, turn: u8 },
    Field { signed: bool, rd: u8, rn: u8, lsb: u8, width: u8 },
    /// Zeros without `rn`.
    Insert { rd: u8, rn: Option<u8>, lsb: u8, width: u8 },
    CountZeros { rd: u8, rm: u8 },
    Reverse { rd: u8, rm: u8 },
    ReverseHalves { rd: u8, rm: u8 },
    ReverseSigned { rd: u8, rm: u8 },
    ReverseBits { rd: u8, rm: u8 },
    Pack { rd: u8, rn: u8, rm: u8, by: By, top: bool },
    Crc { size: u8, castagnoli: bool, rd: u8, rn: u8, rm: u8 },

    Saturate { signed: bool, rd: u8, rn: u8, bits: u8, by: By },
    SaturateTwo { signed: bool, rd: u8, rn: u8, bits: u8 },
    /// Sums that stop at the largest and smallest number.
    AddSaturated { rd: u8, rn: u8, rm: u8, double: bool, sub: bool },
    /// Several small sums at once. `kind` is what the instruction says: signed, saturated, halved, and the same unsigned.
    Parallel { kind: u8, what: u8, rd: u8, rn: u8, rm: u8 },
    SelectBytes { rd: u8, rn: u8, rm: u8 },
    Differences { rd: u8, rn: u8, rm: u8, ra: Option<u8> },

    Memory { way: Way, size: u8, rt: u8, rn: u8, offset: Offset, index: Index },
    Two { load: bool, rt: u8, rt2: u8, rn: u8, offset: Offset, index: Index },
    /// `start` is where the lowest register is, relative to `rn`, and `after` what `rn` changes by.
    Many { load: bool, rn: u8, list: u16, start: i32, after: Option<i32> },
    LoadExclusive { size: u8, rt: u8, rt2: u8, rn: u8, offset: u32 },
    StoreExclusive { size: u8, rd: u8, rt: u8, rt2: u8, rn: u8, offset: u32 },
    StoreRelease { size: u8, rt: u8, rn: u8 },

    /// Targets say in their lowest bit whether there is Thumb code.
    Branch { link: bool, target: u32 },
    BranchReg { link: bool, rm: u8 },
    BranchZero { nonzero: bool, rn: u8, target: u32 },
    Table { half: bool, rn: u8, rm: u8 },

    Supervisor(u32),
    Breakpoint(u16),
    ReadStatus { rd: u8 },
    WriteStatus { rn: u8, flags: bool, bytes: bool },
    WriteStatusImm { value: u32, flags: bool, bytes: bool },
    /// Registers of the system, by CRn, op1, CRm and op2.
    ReadSystem { rt: u8, name: [u8; 4] },
    WriteSystem { rt: u8, name: [u8; 4] },
    ReadCounter { lo: u8, hi: u8 },
    Barrier,
    ClearExclusive,
    Nop,
    /// The next instructions have conditions.
    IfThen(u8),

    /// Floating point and vectors, as the ARM form has them.
    Float(u32),
    Vector(u32),
    Elements(u32),
    Undefined,
}

/// An instruction with its condition, which is 14 for always.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Decoded {
    pub op: Op,
    pub cond: u8,
    pub size: u8,
}

pub const ALWAYS: u8 = 14;

pub const N: u8 = 8;
pub const Z: u8 = 4;
pub const C: u8 = 2;
pub const V: u8 = 1;
pub const ALL: u8 = 15;

/// The flags that a condition looks at.
pub fn flags_of(cond: u8) -> u8 {
    [Z, C, N, V, C | Z, N | V, N | V | Z, 0][cond as usize >> 1 & 7]
}

impl Source {
    fn uses_carry(self) -> bool {
        matches!(self, Source::Reg(_, By::Extend))
    }

    /// Whether the shift decides about the carry. One by a register may leave it alone.
    pub fn has_carry(self) -> bool {
        !matches!(self, Source::Imm(_, None) | Source::Reg(_, By::Nothing))
    }
}

impl Decoded {
    /// Which flags it reads, and which ones it always writes.
    pub fn flags(&self) -> (u8, u8) {
        let (read, written) = match self.op {
            Op::Data { op, set, source, .. } => {
                let carry = matches!(op, Data::Adc | Data::Sbc | Data::Rsc) || source.uses_carry();
                let keeps = set && op.is_logic() && matches!(source, Source::Shifted(..));
                let written = match (set, op.is_logic()) {
                    (false, _) => 0,
                    (true, false) => ALL,
                    (true, true) if source.has_carry() && !keeps => N | Z | C,
                    (true, true) => N | Z,
                };
                (if carry || keeps { C } else { 0 }, written)
            }
            Op::Mul { set: true, .. } | Op::MulLong { set: true, .. } => (0, N | Z),
            Op::WriteStatus { flags: true, .. } | Op::WriteStatusImm { flags: true, .. } => (0, ALL),
            // Comparisons put aside what they must not change, and `VMRS` can take all flags from one.
            Op::Float(w) if w & 0x0fff_ffff == 0x0ef1_fa10 => (0, ALL),
            // VSEL chooses by the flags.
            Op::Float(w) if w >> 28 == 15 && w >> 23 & 1 == 0 => (ALL, 0),
            Op::Nop | Op::Float(_) | Op::Vector(_) | Op::Elements(_) | Op::IfThen(_) => (0, 0),
            // Whoever may stop the program or go elsewhere shows all of them.
            Op::Branch { .. } | Op::BranchReg { .. } | Op::BranchZero { .. } | Op::Table { .. } => (ALL, 0),
            Op::Supervisor(_) | Op::Breakpoint(_) | Op::Undefined | Op::ReadStatus { .. } => (ALL, 0),
            _ => (0, 0),
        };
        if self.cond >= ALWAYS { (read | self.leaves(), written) } else { (read | flags_of(self.cond) | self.leaves(), 0) }
    }

    /// All flags, if the program goes on somewhere else after this.
    fn leaves(&self) -> u8 {
        let leaves = match self.op {
            Op::Data { op, rd, .. } => rd == 15 && op.has_result(),
            Op::Memory { way, rt, .. } => rt == 15 && way != Way::Store,
            Op::Many { load, list, .. } => load && list >> 15 != 0,
            _ => false,
        };
        if leaves { ALL } else { 0 }
    }
}
