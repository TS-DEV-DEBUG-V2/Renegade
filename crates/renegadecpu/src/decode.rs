// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/decode.rs
//   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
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

//! ARM64 decoding, shared by the interpreter and the JITs.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Logic { And, Orr, Eor }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shift { Lsl, Lsr, Asr, Ror }

/// Second operand of the register forms.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operand {
    Imm(u64),
    Shifted { rm: u8, shift: Shift, amount: u8 },
    /// `option` is the architectural extend: UXTB to UXTX, SXTB to SXTX.
    Extended { rm: u8, option: u8, amount: u8 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unary { Rbit, Rev16, Rev32, Rev64, Clz, Cls }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binary { Udiv, Sdiv, Shift(Shift), Crc32 { size: u8, castagnoli: bool } }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wide { Neg, Zero, Keep }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field { Signed, Insert, Unsigned }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Addr {
    Offset(i64),
    Pre(i64),
    Post(i64),
    Register { rm: u8, option: u8, amount: u8 },
}

/// What a transfer register is. `size` is log2 of the bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Int,
    /// Sign-extending load, to 64 bits or to 32.
    Signed { to64: bool },
    Vector,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Inst {
    Adr { page: bool, rd: u8, offset: i64 },
    /// `sp` means that register 31 is SP for Rn, and for Rd when flags are not set.
    AddSub { wide: bool, sub: bool, set: bool, sp: bool, rd: u8, rn: u8, op: Operand },
    AddSubCarry { wide: bool, sub: bool, set: bool, rd: u8, rn: u8, rm: u8 },
    /// `imm` forms without flags write SP.
    Logic { wide: bool, kind: Logic, invert: bool, set: bool, rd: u8, rn: u8, op: Operand },
    MoveWide { wide: bool, kind: Wide, rd: u8, imm: u16, shift: u8 },
    Bitfield { wide: bool, kind: Field, rd: u8, rn: u8, immr: u8, imms: u8 },
    Extract { wide: bool, rd: u8, rn: u8, rm: u8, lsb: u8 },
    CondCompare { wide: bool, sub: bool, rn: u8, op: Operand, nzcv: u8, cond: u8 },
    CondSelect { wide: bool, invert: bool, increment: bool, rd: u8, rn: u8, rm: u8, cond: u8 },
    Unary { wide: bool, op: Unary, rd: u8, rn: u8 },
    Binary { wide: bool, op: Binary, rd: u8, rn: u8, rm: u8 },
    MulAdd { wide: bool, sub: bool, rd: u8, rn: u8, rm: u8, ra: u8 },
    MulAddLong { signed: bool, sub: bool, rd: u8, rn: u8, rm: u8, ra: u8 },
    MulHigh { signed: bool, rd: u8, rn: u8, rm: u8 },

    Branch { link: bool, offset: i64 },
    BranchCond { cond: u8, offset: i64 },
    BranchZero { wide: bool, nonzero: bool, rt: u8, offset: i64 },
    BranchBit { nonzero: bool, bit: u8, rt: u8, offset: i64 },
    BranchReg { link: bool, rn: u8 },

    Load { size: u8, kind: Kind, rt: u8, rn: u8, addr: Addr },
    Store { size: u8, vector: bool, rt: u8, rn: u8, addr: Addr },
    LoadLiteral { size: u8, kind: Kind, rt: u8, offset: i64 },
    LoadPair { size: u8, kind: Kind, rt: u8, rt2: u8, rn: u8, addr: Addr },
    StorePair { size: u8, vector: bool, rt: u8, rt2: u8, rn: u8, addr: Addr },
    LoadExclusive { size: u8, pair: bool, rt: u8, rt2: u8, rn: u8 },
    StoreExclusive { size: u8, pair: bool, rs: u8, rt: u8, rt2: u8, rn: u8 },

    Svc(u16),
    Brk(u16),
    /// A store that everything before it is done for, and that later reads wait for.
    StoreRelease { size: u8, rt: u8, rn: u8 },

    /// Hints, prefetches, cache maintenance, and barriers that hosts have on their own.
    Nop,
    /// Every access before it is done before any after it.
    Barrier,
    ClearExclusive,
    ZeroCacheLine { rt: u8 },
    /// `reg` packs op0, op1, CRn, CRm and op2 as the instruction does.
    ReadSystem { reg: u16, rt: u8 },
    WriteSystem { reg: u16, rt: u8 },

    /// Floating point and vector instructions, not decoded further yet.
    Float(u32),
    Undefined(u32),
}

/// `len` bits of `w` from `at`.
fn bits(w: u32, at: u32, len: u32) -> u32 {
    w >> at & ((1 << len) - 1)
}

fn bit(w: u32, at: u32) -> bool {
    w >> at & 1 != 0
}

fn signed(w: u32, at: u32, len: u32) -> i64 {
    (((w >> at) as i64) << (64 - len)) >> (64 - len)
}

fn reg(w: u32, at: u32) -> u8 {
    bits(w, at, 5) as u8
}

fn shift_kind(v: u32) -> Shift {
    [Shift::Lsl, Shift::Lsr, Shift::Asr, Shift::Ror][v as usize & 3]
}

/// Expands a logical immediate. `None` for the reserved encodings.
pub fn logical_imm(wide: bool, n: u32, immr: u32, imms: u32) -> Option<u64> {
    let pattern = n << 6 | (!imms & 0x3f);
    if pattern < 2 || (!wide && n != 0) {
        return None;
    }
    let size = 1u32 << pattern.ilog2();
    let (ones, rotate) = ((imms & (size - 1)) + 1, immr & (size - 1));
    if ones == size {
        return None;
    }
    let mut value = (1u64 << ones) - 1;
    if rotate != 0 {
        value = value >> rotate | value << (size - rotate);
    }
    if size < 64 {
        value &= (1 << size) - 1;
    }
    let mut width = size;
    while width < 64 {
        value |= value << width;
        width *= 2;
    }
    Some(if wide { value } else { value & 0xffff_ffff })
}

pub fn decode(w: u32) -> Inst {
    match bits(w, 25, 4) {
        8 | 9 => data_immediate(w),
        10 | 11 => branch_system(w),
        4 | 6 | 12 | 14 => load_store(w),
        5 | 13 => data_register(w),
        7 | 15 => Some(Inst::Float(w)),
        _ => None,
    }
    .unwrap_or(Inst::Undefined(w))
}

fn data_immediate(w: u32) -> Option<Inst> {
    let (wide, rd, rn) = (bit(w, 31), reg(w, 0), reg(w, 5));
    let (n, immr, imms) = (bits(w, 22, 1), bits(w, 16, 6), bits(w, 10, 6));
    let fits = n == wide as u32 && (wide || (immr < 32 && imms < 32));
    Some(match bits(w, 23, 3) {
        0 | 1 => {
            let imm = signed(w, 5, 19) << 2 | bits(w, 29, 2) as i64;
            let page = bit(w, 31);
            Inst::Adr { page, rd, offset: if page { imm << 12 } else { imm } }
        }
        2 => {
            let imm = (bits(w, 10, 12) as u64) << if bit(w, 22) { 12 } else { 0 };
            Inst::AddSub { wide, sub: bit(w, 30), set: bit(w, 29), sp: true, rd, rn, op: Operand::Imm(imm) }
        }
        4 => {
            let opc = bits(w, 29, 2);
            let kind = [Logic::And, Logic::Orr, Logic::Eor, Logic::And][opc as usize];
            let op = Operand::Imm(logical_imm(wide, n, immr, imms)?);
            Inst::Logic { wide, kind, invert: false, set: opc == 3, rd, rn, op }
        }
        5 => {
            let kind = [Some(Wide::Neg), None, Some(Wide::Zero), Some(Wide::Keep)][bits(w, 29, 2) as usize]?;
            let shift = bits(w, 21, 2) as u8 * 16;
            if !wide && shift > 16 {
                return None;
            }
            Inst::MoveWide { wide, kind, rd, imm: bits(w, 5, 16) as u16, shift }
        }
        6 if fits => {
            let kind = [Some(Field::Signed), Some(Field::Insert), Some(Field::Unsigned), None][bits(w, 29, 2) as usize]?;
            Inst::Bitfield { wide, kind, rd, rn, immr: immr as u8, imms: imms as u8 }
        }
        7 if fits && bits(w, 29, 2) == 0 && !bit(w, 21) => {
            Inst::Extract { wide, rd, rn, rm: reg(w, 16), lsb: imms as u8 }
        }
        _ => return None,
    })
}

fn branch_system(w: u32) -> Option<Inst> {
    let rt = reg(w, 0);
    let imm16 = bits(w, 5, 16) as u16;
    Some(if bits(w, 26, 5) == 0b00101 {
        Inst::Branch { link: bit(w, 31), offset: signed(w, 0, 26) << 2 }
    } else if bits(w, 25, 6) == 0b011010 {
        Inst::BranchZero { wide: bit(w, 31), nonzero: bit(w, 24), rt, offset: signed(w, 5, 19) << 2 }
    } else if bits(w, 25, 6) == 0b011011 {
        let bit_number = (bits(w, 31, 1) << 5 | bits(w, 19, 5)) as u8;
        Inst::BranchBit { nonzero: bit(w, 24), bit: bit_number, rt, offset: signed(w, 5, 14) << 2 }
    } else if w & 0xff00_0010 == 0x5400_0000 {
        Inst::BranchCond { cond: bits(w, 0, 4) as u8, offset: signed(w, 5, 19) << 2 }
    } else if w & 0xffe0_001f == 0xd400_0001 {
        Inst::Svc(imm16)
    } else if w & 0xffe0_001f == 0xd420_0000 {
        Inst::Brk(imm16)
    } else if matches!(w & 0xffff_fc1f, 0xd61f_0000 | 0xd65f_0000) {
        Inst::BranchReg { link: false, rn: reg(w, 5) }
    } else if w & 0xffff_fc1f == 0xd63f_0000 {
        Inst::BranchReg { link: true, rn: reg(w, 5) }
    } else if w & 0xffff_f0ff == 0xd503_305f {
        Inst::ClearExclusive
    } else if w & 0xffff_f3df == 0xd503_339f {
        // DMB and DSB for reads and writes. x86-64 already does what the weaker ones are for.
        Inst::Barrier
    } else if w & 0xffff_f01f == 0xd503_201f || w & 0xffff_f01f == 0xd503_301f {
        Inst::Nop
    } else if w & 0xffff_ffe0 == 0xd50b_7420 {
        Inst::ZeroCacheLine { rt }
    } else if w & 0xfff8_f000 == 0xd508_7000 {
        // IC and DC. Writes to code are noticed by the memory itself.
        Inst::Nop
    } else if w & 0xfff0_0000 == 0xd530_0000 {
        Inst::ReadSystem { reg: imm16, rt }
    } else if w & 0xfff0_0000 == 0xd510_0000 {
        Inst::WriteSystem { reg: imm16, rt }
    } else {
        return None;
    })
}

fn load_store(w: u32) -> Option<Inst> {
    let (rt, rn, rt2) = (reg(w, 0), reg(w, 5), reg(w, 10));
    let (vector, top) = (bit(w, 26), bits(w, 30, 2) as u8);
    match bits(w, 27, 3) {
        1 if vector => Some(Inst::Float(w)),
        1 if !bit(w, 24) => {
            let (ordered, load, pair) = (bit(w, 23), bit(w, 22), bit(w, 21));
            if ordered {
                // LDAR and STLR. Hosts read in order, but may read before an earlier write is done.
                let addr = Addr::Offset(0);
                return match (pair, bit(w, 15), load) {
                    (false, true, true) => Some(Inst::Load { size: top, kind: Kind::Int, rt, rn, addr }),
                    (false, true, false) => Some(Inst::StoreRelease { size: top, rt, rn }),
                    _ => None,
                };
            }
            if pair && top < 2 {
                return None;
            }
            Some(if load {
                Inst::LoadExclusive { size: top, pair, rt, rt2, rn }
            } else {
                Inst::StoreExclusive { size: top, pair, rs: reg(w, 16), rt, rt2, rn }
            })
        }
        3 if !bit(w, 24) => {
            let offset = signed(w, 5, 19) << 2;
            Some(match (vector, top) {
                (true, 3) => return None,
                (true, _) => Inst::LoadLiteral { size: 2 + top, kind: Kind::Vector, rt, offset },
                (false, 0 | 1) => Inst::LoadLiteral { size: 2 + top, kind: Kind::Int, rt, offset },
                (false, 2) => Inst::LoadLiteral { size: 2, kind: Kind::Signed { to64: true }, rt, offset },
                _ => Inst::Nop,
            })
        }
        5 => {
            let load = bit(w, 22);
            let (size, kind) = match (vector, top) {
                (true, 0..=2) => (2 + top, Kind::Vector),
                (false, 0) => (2, Kind::Int),
                (false, 1) if load && bits(w, 23, 2) != 0 => (2, Kind::Signed { to64: true }),
                (false, 2) => (3, Kind::Int),
                _ => return None,
            };
            let imm = signed(w, 15, 7) << size;
            let addr = match bits(w, 23, 2) {
                1 => Addr::Post(imm),
                3 => Addr::Pre(imm),
                _ => Addr::Offset(imm),
            };
            Some(if load {
                Inst::LoadPair { size, kind, rt, rt2, rn, addr }
            } else {
                Inst::StorePair { size, vector, rt, rt2, rn, addr }
            })
        }
        7 => {
            let opc = bits(w, 22, 2);
            let size = if vector && opc >= 2 { if top == 0 { 4 } else { return None } } else { top };
            let addr = if bit(w, 24) {
                Addr::Offset((bits(w, 10, 12) as i64) << size)
            } else if !bit(w, 21) {
                let imm = signed(w, 12, 9);
                match bits(w, 10, 2) {
                    1 => Addr::Post(imm),
                    3 => Addr::Pre(imm),
                    2 if vector => return None,
                    _ => Addr::Offset(imm),
                }
            } else {
                let option = bits(w, 13, 3) as u8;
                if bits(w, 10, 2) != 2 || option & 2 == 0 {
                    return None;
                }
                Addr::Register { rm: reg(w, 16), option, amount: if bit(w, 12) { size } else { 0 } }
            };
            let kind = match (vector, opc) {
                (true, 0 | 2) | (false, 0) => return Some(Inst::Store { size, vector, rt, rn, addr }),
                (true, _) => Kind::Vector,
                (false, 1) => Kind::Int,
                (false, 2) if size == 3 => return Some(Inst::Nop),
                (false, 2) => Kind::Signed { to64: true },
                _ if size < 2 => Kind::Signed { to64: false },
                _ => return None,
            };
            Some(Inst::Load { size, kind, rt, rn, addr })
        }
        _ => None,
    }
}

fn data_register(w: u32) -> Option<Inst> {
    let (wide, rd, rn, rm) = (bit(w, 31), reg(w, 0), reg(w, 5), reg(w, 16));
    let (sub, set) = (bit(w, 30), bit(w, 29));
    let amount = bits(w, 10, 6) as u8;
    let shifted = Operand::Shifted { rm, shift: shift_kind(bits(w, 22, 2)), amount };
    Some(match bits(w, 24, 5) {
        0b01010 if wide || amount < 32 => {
            let opc = bits(w, 29, 2);
            let kind = [Logic::And, Logic::Orr, Logic::Eor, Logic::And][opc as usize];
            Inst::Logic { wide, kind, invert: bit(w, 21), set: opc == 3, rd, rn, op: shifted }
        }
        0b01011 if !bit(w, 21) => {
            if bits(w, 22, 2) == 3 || (!wide && amount >= 32) {
                return None;
            }
            Inst::AddSub { wide, sub, set, sp: false, rd, rn, op: shifted }
        }
        0b01011 if bits(w, 22, 2) == 0 && bits(w, 10, 3) <= 4 => {
            let op = Operand::Extended { rm, option: bits(w, 13, 3) as u8, amount: bits(w, 10, 3) as u8 };
            Inst::AddSub { wide, sub, set, sp: true, rd, rn, op }
        }
        0b11010 => match bits(w, 21, 3) {
            0 if amount == 0 => Inst::AddSubCarry { wide, sub, set, rd, rn, rm },
            2 if set && !bit(w, 10) && !bit(w, 4) => {
                let op = if bit(w, 11) {
                    Operand::Imm(rm as u64)
                } else {
                    Operand::Shifted { rm, shift: Shift::Lsl, amount: 0 }
                };
                Inst::CondCompare { wide, sub, rn, op, nzcv: bits(w, 0, 4) as u8, cond: bits(w, 12, 4) as u8 }
            }
            4 if !set && !bit(w, 11) => Inst::CondSelect {
                wide, invert: sub, increment: bit(w, 10), rd, rn, rm, cond: bits(w, 12, 4) as u8,
            },
            6 if set => return None,
            6 if sub => {
                let op = match (rm, amount) {
                    (0, 0) => Unary::Rbit,
                    (0, 1) => Unary::Rev16,
                    (0, 2) => Unary::Rev32,
                    (0, 3) if wide => Unary::Rev64,
                    (0, 4) => Unary::Clz,
                    (0, 5) => Unary::Cls,
                    _ => return None,
                };
                Inst::Unary { wide, op, rd, rn }
            }
            6 => {
                let op = match amount {
                    2 => Binary::Udiv,
                    3 => Binary::Sdiv,
                    8..=11 => Binary::Shift(shift_kind(amount as u32)),
                    16..=23 if wide == (amount & 3 == 3) => {
                        Binary::Crc32 { size: amount & 3, castagnoli: amount & 4 != 0 }
                    }
                    _ => return None,
                };
                Inst::Binary { wide, op, rd, rn, rm }
            }
            _ => return None,
        },
        0b11011 if !sub && !set => {
            let (ra, minus) = (reg(w, 10), bit(w, 15));
            match bits(w, 21, 3) {
                0 => Inst::MulAdd { wide, sub: minus, rd, rn, rm, ra },
                op @ (1 | 5) if wide => Inst::MulAddLong { signed: op == 1, sub: minus, rd, rn, rm, ra },
                op @ (2 | 6) if wide && !minus => Inst::MulHigh { signed: op == 2, rd, rn, rm },
                _ => return None,
            }
        }
        _ => return None,
    })
}
