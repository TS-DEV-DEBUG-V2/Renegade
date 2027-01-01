// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/thumb2.rs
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


//! Reads Thumb instructions of four bytes, with the first two in the upper half.

use super::arm::{bit, bits, by, coprocessor, many, reg, shift, some};
use super::op::{Data, Decoded, Halves, Offset, Op, Source, ALWAYS};
use super::words::{Index, Way};

const PC: u8 = 15;

pub fn decode(w: u32, pc: u32) -> Decoded {
    let (op, cond) = match (bits(w, 27, 2), bit(w, 15)) {
        (2, true) => match branch(w, pc) {
            Some(found) => found,
            None => (system(w).unwrap_or(Op::Undefined), ALWAYS),
        },
        (1, _) => (first(w, pc).unwrap_or(Op::Undefined), ALWAYS),
        (2, false) => (immediate(w, pc).unwrap_or(Op::Undefined), ALWAYS),
        _ => (third(w, pc).unwrap_or(Op::Undefined), ALWAYS),
    };
    Decoded { op, cond, size: 4 }
}

fn branch(w: u32, pc: u32) -> Option<(Op, u8)> {
    let sign = bits(w, 26, 1);
    let (one, two) = (bits(w, 13, 1), bits(w, 11, 1));
    let here = pc.wrapping_add(4);
    if !bit(w, 14) && !bit(w, 12) {
        let cond = bits(w, 22, 4) as u8;
        if cond >= ALWAYS {
            return None;
        }
        let offset = sign << 20 | two << 19 | one << 18 | bits(w, 16, 6) << 12 | bits(w, 0, 11) << 1;
        let offset = (offset << 11) as i32 >> 11;
        return Some((Op::Branch { link: false, target: here.wrapping_add(offset as u32) | 1 }, cond));
    }
    let (one, two) = (!(one ^ sign) & 1, !(two ^ sign) & 1);
    let offset = sign << 24 | one << 23 | two << 22 | bits(w, 16, 10) << 12 | bits(w, 0, 11) << 1;
    let offset = (offset << 7) as i32 >> 7;
    let (link, stays) = (bit(w, 14), bit(w, 12));
    let target = if stays { here.wrapping_add(offset as u32) | 1 } else { (here & !3).wrapping_add(offset as u32) & !3 };
    Some((Op::Branch { link, target }, ALWAYS))
}

fn system(w: u32) -> Option<Op> {
    Some(match bits(w, 20, 7) {
        0x38 => Op::WriteStatus { rn: reg(w, 16), flags: bit(w, 11), bytes: bit(w, 10) },
        0x3a if bits(w, 8, 3) == 0 => Op::Nop,
        0x3b => match bits(w, 4, 4) {
            2 => Op::ClearExclusive,
            4..=6 => Op::Barrier,
            _ => return None,
        },
        0x3e => Op::ReadStatus { rd: reg(w, 8) },
        _ => return None,
    })
}

/// A number that is a byte in one of several patterns, or a byte turned by more.
fn expand(w: u32) -> (u32, Option<bool>) {
    let (code, byte) = (bits(w, 26, 1) << 3 | bits(w, 12, 3), bits(w, 0, 8));
    match code {
        0 => (byte, None),
        1 => (byte | byte << 16, None),
        2 => (byte << 8 | byte << 24, None),
        3 => (byte * 0x0101_0101, None),
        _ => {
            let v = (byte | 0x80).rotate_right(code << 1 | byte >> 7);
            (v, Some(v >> 31 != 0))
        }
    }
}

/// The same numbers stand for these here and in the forms with registers.
fn data(w: u32, source: Source) -> Option<Op> {
    use Data::*;
    let (set, rn, rd) = (bit(w, 20), reg(w, 16), reg(w, 8));
    let only_flags = set && rd == PC;
    let op = match bits(w, 21, 4) {
        0 if only_flags => Tst,
        0 => And,
        1 => Bic,
        2 if rn == PC => Mov,
        2 => Orr,
        3 if rn == PC => Mvn,
        3 => Orn,
        4 if only_flags => Teq,
        4 => Eor,
        8 if only_flags => Cmn,
        8 => Add,
        10 => Adc,
        11 => Sbc,
        13 if only_flags => Cmp,
        13 => Sub,
        14 => Rsb,
        _ => return None,
    };
    Some(Op::Data { op, set, rd, rn, source })
}

fn immediate(w: u32, pc: u32) -> Option<Op> {
    let (rn, rd) = (reg(w, 16), reg(w, 8));
    if !bit(w, 25) {
        let (v, carry) = expand(w);
        return data(w, Source::Imm(v, carry));
    }
    let imm = bits(w, 26, 1) << 11 | bits(w, 12, 3) << 8 | bits(w, 0, 8);
    let (lsb, last) = ((bits(w, 12, 3) << 2 | bits(w, 6, 2)) as u8, bits(w, 0, 5) as u8);
    let base = pc.wrapping_add(4) & !3;
    let plain = |op| Op::Data { op, set: false, rd, rn, source: Source::Imm(imm, None) };
    Some(match bits(w, 20, 5) {
        0 if rn == PC => Op::Address { rd, value: base.wrapping_add(imm) },
        0 => plain(Data::Add),
        10 if rn == PC => Op::Address { rd, value: base.wrapping_sub(imm) },
        10 => plain(Data::Sub),
        op @ (4 | 12) => Op::MoveHalf { rd, imm: (bits(w, 16, 4) << 12 | imm) as u16, top: op == 12 },
        op @ (18 | 26) if lsb == 0 && bit(w, 21) => {
            let signed = op == 18;
            Op::SaturateTwo { signed, rd, rn, bits: last + signed as u8 }
        }
        op @ (16 | 18 | 24 | 26) => {
            let signed = op < 24;
            let by = by(if bit(w, 21) { 2 } else { 0 }, lsb as u32);
            Op::Saturate { signed, rd, rn, bits: last + signed as u8, by }
        }
        op @ (20 | 28) => Op::Field { signed: op == 20, rd, rn, lsb, width: last + 1 },
        22 => Op::Insert { rd, rn: some(rn), lsb, width: (last + 1).checked_sub(lsb).filter(|&n| n != 0)? },
        _ => return None,
    })
}

/// ARM has the bit for numbers without a sign elsewhere.
fn vector(w: u32) -> Op {
    Op::Vector(w & 0x00ff_ffff | 0xf200_0000 | bits(w, 28, 1) << 24)
}

fn first(w: u32, _pc: u32) -> Option<Op> {
    let (rn, rt, rt2) = (reg(w, 16), reg(w, 12), reg(w, 8));
    if bit(w, 26) {
        if bits(w, 24, 2) == 3 {
            return Some(vector(w));
        }
        return coprocessor(w & 0x0fff_ffff | 0xe000_0000);
    }
    if bit(w, 25) {
        let by = by(bits(w, 4, 2), bits(w, 12, 3) << 2 | bits(w, 6, 2));
        if bits(w, 21, 4) == 6 {
            let top = bit(w, 5);
            return Some(Op::Pack { rd: reg(w, 8), rn, rm: reg(w, 0), by, top });
        }
        return data(w, Source::Reg(reg(w, 0), by));
    }
    let load = bit(w, 20);
    if !bit(w, 22) {
        let list = w as u16;
        return match bits(w, 23, 2) {
            1 => Some(many(load, rn, list, true, false, bit(w, 21))),
            2 => Some(many(load, rn, list, false, true, bit(w, 21))),
            _ => None,
        };
    }
    let (before, up, back) = (bit(w, 24), bit(w, 23), bit(w, 21));
    if before || back {
        let imm = bits(w, 0, 8) as i32 * 4;
        let index = match (before, back) {
            (false, _) => Index::After,
            (true, true) => Index::Before,
            (true, false) => Index::Offset,
        };
        return Some(Op::Two { load, rt, rt2, rn, offset: Offset::Imm(if up { imm } else { -imm }), index });
    }
    if !up {
        let offset = bits(w, 0, 8) * 4;
        return Some(if load {
            Op::LoadExclusive { size: 2, rt, rt2: 0, rn, offset }
        } else {
            Op::StoreExclusive { size: 2, rd: rt2, rt, rt2: 0, rn, offset }
        });
    }
    let (kind, size) = (bits(w, 6, 2), bits(w, 4, 2) as u8);
    Some(match (kind, load) {
        (0, true) if size < 2 => Op::Table { half: size == 1, rn, rm: reg(w, 0) },
        (1 | 3, true) => Op::LoadExclusive { size, rt, rt2, rn, offset: 0 },
        (1 | 3, false) => Op::StoreExclusive { size, rd: reg(w, 0), rt, rt2, rn, offset: 0 },
        (2, true) if size < 3 => Op::Memory { way: Way::Load, size, rt, rn, offset: Offset::Imm(0), index: Index::Offset },
        (2, false) if size < 3 => Op::StoreRelease { size, rt, rn },
        _ => return None,
    })
}

fn single(w: u32) -> Option<Op> {
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    let (load, signed, size) = (bit(w, 20), bit(w, 24), bits(w, 21, 2) as u8);
    let way = match (load, signed) {
        (true, true) if size < 2 => Way::LoadSigned,
        (true, false) => Way::Load,
        (false, false) => Way::Store,
        _ => return None,
    };
    if load && rt == PC && size < 2 {
        // Hints to read something soon.
        return Some(Op::Nop);
    }
    let imm = bits(w, 0, 12) as i32;
    let (offset, index) = if rn == PC {
        (Offset::Imm(if bit(w, 23) { imm } else { -imm }), Index::Offset)
    } else if bit(w, 23) {
        (Offset::Imm(imm), Index::Offset)
    } else if bit(w, 11) {
        let imm = bits(w, 0, 8) as i32;
        let index = match (bit(w, 10), bit(w, 8)) {
            (true, true) => Index::Before,
            (true, false) => Index::Offset,
            (false, _) => Index::After,
        };
        (Offset::Imm(if bit(w, 9) { imm } else { -imm }), index)
    } else {
        (Offset::Reg { rm: reg(w, 0), sub: false, by: by(0, bits(w, 4, 2)) }, Index::Offset)
    };
    Some(Op::Memory { way, size, rt, rn, offset, index })
}

fn third(w: u32, _pc: u32) -> Option<Op> {
    if bit(w, 26) {
        return if bits(w, 24, 2) == 3 {
            Some(vector(w))
        } else {
            Some(Op::Float(w)).filter(|_| bits(w, 9, 3) == 5)
        };
    }
    match bits(w, 24, 2) {
        0 => single(w),
        1 if !bit(w, 20) => Some(Op::Elements(w & 0x00ff_ffff | 0xf400_0000)),
        1 => single(w),
        2 => registers(w),
        _ => multiply(w),
    }
}

fn registers(w: u32) -> Option<Op> {
    let (rn, rd, rm) = (reg(w, 16), reg(w, 8), reg(w, 0));
    let (op1, op2) = (bits(w, 20, 4), bits(w, 4, 4));
    if bits(w, 12, 4) != 15 {
        return None;
    }
    let turn = bits(w, 4, 2) as u8 * 8;
    Some(match (op1, op2) {
        (0..=7, 0) => {
            let source = Source::Shifted(rn, shift(op1 >> 1), rm);
            Op::Data { op: Data::Mov, set: op1 & 1 != 0, rd, rn: 0, source }
        }
        (0 | 1, 8..) => Op::Extend { signed: op1 == 0, half: true, rd, rn: some(rn), rm, turn },
        (4 | 5, 8..) => Op::Extend { signed: op1 == 4, half: false, rd, rn: some(rn), rm, turn },
        (2 | 3, 8..) => Op::ExtendTwo { signed: op1 == 2, rd, rn: some(rn), rm, turn },
        (8.., 0..=2 | 4..=6) => {
            // ARM has these in another order.
            let what = [4, 0, 1, 9, 7, 3, 2, 9][op1 as usize - 8];
            if what == 9 {
                return None;
            }
            Op::Parallel { kind: (op2 - op2 / 4) as u8, what, rd, rn, rm }
        }
        (8, 8..=11) => Op::AddSaturated { rd, rn: rm, rm: rn, double: op2 & 1 != 0, sub: op2 & 2 != 0 },
        (9, 8) => Op::Reverse { rd, rm },
        (9, 9) => Op::ReverseHalves { rd, rm },
        (9, 10) => Op::ReverseBits { rd, rm },
        (9, 11) => Op::ReverseSigned { rd, rm },
        (10, 8) => Op::SelectBytes { rd, rn, rm },
        (11, 8) => Op::CountZeros { rd, rm },
        (12 | 13, 8..=10) => Op::Crc { size: (op2 & 3) as u8, castagnoli: op1 == 13, rd, rn, rm },
        _ => return None,
    })
}

fn multiply(w: u32) -> Option<Op> {
    let (rn, ra, rd, rm) = (reg(w, 16), reg(w, 12), reg(w, 8), reg(w, 0));
    let (op1, op2) = (bits(w, 20, 3), bits(w, 4, 4));
    let halves = Halves { n: bit(w, 5), m: bit(w, 4) };
    let low = op2 & 1 != 0;
    if !bit(w, 23) {
        let ra = some(ra);
        return Some(match (op1, op2) {
            (0, 0) => Op::Mul { set: false, sub: false, rd, rn, rm, ra },
            (0, 1) => Op::Mul { set: false, sub: true, rd, rn, rm, ra },
            (1, 0..=3) => Op::MulHalves { rd, rn, rm, ra, halves },
            (2 | 4, 0 | 1) => Op::MulDual { rd, rn, rm, ra, swap: low, sub: op1 == 4 },
            (3, 0 | 1) => Op::MulWordHalf { rd, rn, rm, ra, top: low },
            (5 | 6, 0 | 1) => Op::MulTop { rd, rn, rm, ra, round: low, sub: op1 == 6 },
            (7, 0) => Op::Differences { rd, rn, rm, ra },
            _ => return None,
        });
    }
    let (lo, hi) = (ra, rd);
    Some(match (op1, op2) {
        (0 | 2 | 4 | 6, 0) => Op::MulLong { signed: op1 & 2 == 0, set: false, add: op1 & 4 != 0, lo, hi, rn, rm },
        (1 | 3, 15) => Op::Divide { signed: op1 == 1, rd, rn, rm },
        (4, 8..=11) => Op::MulHalvesLong { lo, hi, rn, rm, halves },
        (4 | 5, 12 | 13) => Op::MulDualLong { lo, hi, rn, rm, swap: low, sub: op1 == 5 },
        (6, 6) => Op::MulAddBoth { lo, hi, rn, rm },
        _ => return None,
    })
}
