// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/arm.rs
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


//! Reads ARM instructions of four bytes.

use super::op::{By, Data, Decoded, Halves, Offset, Op, Source, ALWAYS};
use super::words::{Index, Way};
use crate::decode::Shift;

pub(super) fn bits(w: u32, at: u32, len: u32) -> u32 {
    w >> at & ((1 << len) - 1)
}

pub(super) fn bit(w: u32, at: u32) -> bool {
    w >> at & 1 != 0
}

pub(super) fn reg(w: u32, at: u32) -> u8 {
    bits(w, at, 4) as u8
}

/// `None` for register 15, where many instructions mean nothing at all.
pub(super) fn some(r: u8) -> Option<u8> {
    (r != 15).then_some(r)
}

/// A shift by a number as instructions say it, where 0 has special meanings.
pub(super) fn by(kind: u32, amount: u32) -> By {
    match (kind & 3, amount as u8) {
        (0, 0) => By::Nothing,
        (0, n) => By::Amount(Shift::Lsl, n),
        (1, n) => By::Amount(Shift::Lsr, if n == 0 { 32 } else { n }),
        (2, n) => By::Amount(Shift::Asr, if n == 0 { 32 } else { n }),
        (_, 0) => By::Extend,
        (_, n) => By::Amount(Shift::Ror, n),
    }
}

pub(super) fn shift(kind: u32) -> Shift {
    [Shift::Lsl, Shift::Lsr, Shift::Asr, Shift::Ror][kind as usize & 3]
}

/// What a block of registers takes, for the four ways to go through memory.
pub(super) fn many(load: bool, rn: u8, list: u16, up: bool, before: bool, back: bool) -> Op {
    let size = list.count_ones() as i32 * 4;
    let start = match (up, before) {
        (true, false) => 0,
        (true, true) => 4,
        (false, true) => -size,
        (false, false) => 4 - size,
    };
    Op::Many { load, rn, list, start, after: back.then_some(if up { size } else { -size }) }
}

pub fn decode(w: u32, pc: u32) -> Decoded {
    let cond = bits(w, 28, 4) as u8;
    let op = if cond == 15 { unconditional(w, pc) } else { conditional(w, pc) };
    Decoded { op: op.unwrap_or(Op::Undefined), cond: cond.min(ALWAYS), size: 4 }
}

fn unconditional(w: u32, pc: u32) -> Option<Op> {
    Some(match bits(w, 25, 3) {
        1 => Op::Vector(w),
        2 if !bit(w, 20) => Op::Elements(w),
        // Hints to read something soon.
        2 | 3 if bits(w, 20, 2) == 1 => Op::Nop,
        2 if bits(w, 20, 8) == 0x57 => match bits(w, 4, 4) {
            1 => Op::ClearExclusive,
            4..=6 => Op::Barrier,
            _ => return None,
        },
        5 => {
            let offset = ((w << 8) as i32 >> 6) + (bit(w, 24) as i32 * 2);
            Op::Branch { link: true, target: pc.wrapping_add(8).wrapping_add(offset as u32) | 1 }
        }
        7 if bits(w, 8, 4) >> 1 == 5 => Op::Float(w),
        _ => return None,
    })
}

fn conditional(w: u32, pc: u32) -> Option<Op> {
    match bits(w, 25, 3) {
        0 if bit(w, 4) && bit(w, 7) => multiply_or_extra(w),
        0 if bits(w, 23, 2) == 2 && !bit(w, 20) => miscellaneous(w),
        0 => {
            let (rm, kind) = (reg(w, 0), bits(w, 5, 2));
            let source = if bit(w, 4) {
                Source::Shifted(rm, shift(kind), reg(w, 8))
            } else {
                Source::Reg(rm, by(kind, bits(w, 7, 5)))
            };
            Some(data(w, source))
        }
        1 if bits(w, 23, 2) == 2 && !bit(w, 20) => {
            let imm = (bits(w, 16, 4) << 12 | bits(w, 0, 12)) as u16;
            match bits(w, 21, 2) {
                0 => Some(Op::MoveHalf { rd: reg(w, 12), imm, top: false }),
                2 => Some(Op::MoveHalf { rd: reg(w, 12), imm, top: true }),
                _ if bits(w, 16, 7) == 0x20 => Some(Op::Nop),
                _ if !bit(w, 22) => {
                    let value = bits(w, 0, 8).rotate_right(bits(w, 8, 4) * 2);
                    Some(Op::WriteStatusImm { value, flags: bit(w, 19), bytes: bit(w, 18) })
                }
                _ => None,
            }
        }
        1 => {
            let turn = bits(w, 8, 4) * 2;
            let value = bits(w, 0, 8).rotate_right(turn);
            Some(data(w, Source::Imm(value, (turn != 0).then_some(value >> 31 != 0))))
        }
        2 => Some(single(w, Offset::Imm(if bit(w, 23) { bits(w, 0, 12) as i32 } else { -(bits(w, 0, 12) as i32) }))),
        3 if bit(w, 4) => media(w),
        3 => {
            let by = by(bits(w, 5, 2), bits(w, 7, 5));
            Some(single(w, Offset::Reg { rm: reg(w, 0), sub: !bit(w, 23), by }))
        }
        4 => Some(many(bit(w, 20), reg(w, 16), w as u16, bit(w, 23), bit(w, 24), bit(w, 21))),
        5 => {
            let target = pc.wrapping_add(8).wrapping_add(((w << 8) as i32 >> 6) as u32);
            Some(Op::Branch { link: bit(w, 24), target })
        }
        6 | 7 if bit(w, 24) && bits(w, 25, 3) == 7 => Some(Op::Supervisor(bits(w, 0, 24))),
        _ => coprocessor(w),
    }
}

/// The same for Thumb, which has these with the condition "always".
pub(super) fn coprocessor(w: u32) -> Option<Op> {
    let number = bits(w, 8, 4);
    if number >> 1 == 5 {
        return Some(Op::Float(w));
    }
    if number != 15 {
        return None;
    }
    if bits(w, 24, 4) == 0b1110 && bit(w, 4) {
        let name = [reg(w, 16), bits(w, 21, 3) as u8, reg(w, 0), bits(w, 5, 3) as u8];
        let rt = reg(w, 12);
        return Some(if bit(w, 20) { Op::ReadSystem { rt, name } } else { Op::WriteSystem { rt, name } });
    }
    // The counters are read into two registers.
    (bits(w, 20, 8) == 0xc5 && reg(w, 0) == 14 && bits(w, 4, 4) < 2).then(|| Op::ReadCounter { lo: reg(w, 12), hi: reg(w, 16) })
}

fn data(w: u32, source: Source) -> Op {
    use Data::*;
    let op = [And, Eor, Sub, Rsb, Add, Adc, Sbc, Rsc, Tst, Teq, Cmp, Cmn, Orr, Mov, Bic, Mvn][bits(w, 21, 4) as usize];
    Op::Data { op, set: bit(w, 20), rd: reg(w, 12), rn: reg(w, 16), source }
}

fn index(w: u32) -> Index {
    match (bit(w, 24), bit(w, 21)) {
        (false, _) => Index::After,
        (true, true) => Index::Before,
        (true, false) => Index::Offset,
    }
}

fn single(w: u32, offset: Offset) -> Op {
    let (rt, rn) = (reg(w, 12), reg(w, 16));
    let (way, size) = (if bit(w, 20) { Way::Load } else { Way::Store }, if bit(w, 22) { 0 } else { 2 });
    Op::Memory { way, size, rt, rn, offset, index: index(w) }
}

fn multiply_or_extra(w: u32) -> Option<Op> {
    let (rd, ra, rs, rm) = (reg(w, 16), reg(w, 12), reg(w, 8), reg(w, 0));
    let set = bit(w, 20);
    if bits(w, 5, 2) == 0 {
        if bit(w, 24) {
            return exclusive(w);
        }
        return Some(match bits(w, 21, 3) {
            0 => Op::Mul { set, sub: false, rd, rn: rm, rm: rs, ra: None },
            1 => Op::Mul { set, sub: false, rd, rn: rm, rm: rs, ra: Some(ra) },
            2 if !set => Op::MulAddBoth { lo: ra, hi: rd, rn: rm, rm: rs },
            3 if !set => Op::Mul { set, sub: true, rd, rn: rm, rm: rs, ra: Some(ra) },
            op @ 4..=7 => Op::MulLong { signed: op & 2 != 0, set, add: op & 1 != 0, lo: ra, hi: rd, rn: rm, rm: rs },
            _ => return None,
        });
    }
    let (rn, rt) = (reg(w, 16), reg(w, 12));
    let offset = if bit(w, 22) {
        let imm = (bits(w, 8, 4) << 4 | bits(w, 0, 4)) as i32;
        Offset::Imm(if bit(w, 23) { imm } else { -imm })
    } else {
        Offset::Reg { rm, sub: !bit(w, 23), by: By::Nothing }
    };
    let index = index(w);
    Some(match (bit(w, 20), bits(w, 5, 2)) {
        (false, 1) => Op::Memory { way: Way::Store, size: 1, rt, rn, offset, index },
        (true, 1) => Op::Memory { way: Way::Load, size: 1, rt, rn, offset, index },
        (true, 2) => Op::Memory { way: Way::LoadSigned, size: 0, rt, rn, offset, index },
        (true, _) => Op::Memory { way: Way::LoadSigned, size: 1, rt, rn, offset, index },
        (false, kind) if rt & 1 == 0 => Op::Two { load: kind == 2, rt, rt2: rt + 1, rn, offset, index },
        _ => return None,
    })
}

fn exclusive(w: u32) -> Option<Op> {
    let size = [2, 3, 0, 1][bits(w, 21, 2) as usize];
    let (rn, load) = (reg(w, 16), bit(w, 20));
    // These say which order others see, and whether anybody is asked at all.
    let (is_exclusive, plain) = (bit(w, 9), bits(w, 8, 2) == 0);
    Some(match (load, is_exclusive) {
        _ if !bit(w, 23) => return None,
        (true, true) => Op::LoadExclusive { size, rt: reg(w, 12), rt2: reg(w, 12) | 1, rn, offset: 0 },
        (false, true) => Op::StoreExclusive { size, rd: reg(w, 12), rt: reg(w, 0), rt2: reg(w, 0) | 1, rn, offset: 0 },
        _ if size == 3 => return None,
        (true, false) if plain => Op::Memory { way: Way::Load, size, rt: reg(w, 12), rn, offset: Offset::Imm(0), index: Index::Offset },
        (false, false) if plain => Op::StoreRelease { size, rt: reg(w, 0), rn },
        _ => return None,
    })
}

fn miscellaneous(w: u32) -> Option<Op> {
    let (op, rm) = (bits(w, 21, 2), reg(w, 0));
    let halves = Halves { n: bit(w, 5), m: bit(w, 6) };
    if bit(w, 7) {
        let (rd, ra, rm, rn) = (reg(w, 16), reg(w, 12), reg(w, 8), rm);
        return Some(match op {
            0 => Op::MulHalves { rd, rn, rm, ra: Some(ra), halves },
            1 => Op::MulWordHalf { rd, rn, rm, ra: (!bit(w, 5)).then_some(ra), top: bit(w, 6) },
            2 => Op::MulHalvesLong { lo: ra, hi: rd, rn, rm, halves },
            _ => Op::MulHalves { rd, rn, rm, ra: None, halves },
        });
    }
    Some(match (bits(w, 4, 3), op) {
        (0, 0) if !bit(w, 9) => Op::ReadStatus { rd: reg(w, 12) },
        (0, 1) if !bit(w, 9) => Op::WriteStatus { rn: rm, flags: bit(w, 19), bytes: bit(w, 18) },
        (1, 1) => Op::BranchReg { link: false, rm },
        (1, 3) => Op::CountZeros { rd: reg(w, 12), rm },
        (3, 1) => Op::BranchReg { link: true, rm },
        (4, 0..=2) => Op::Crc { size: op as u8, castagnoli: bit(w, 9), rd: reg(w, 12), rn: reg(w, 16), rm },
        (5, _) => Op::AddSaturated { rd: reg(w, 12), rn: rm, rm: reg(w, 16), double: bit(w, 22), sub: bit(w, 21) },
        (7, 1) => Op::Breakpoint((bits(w, 8, 12) << 4 | bits(w, 0, 4)) as u16),
        _ => return None,
    })
}

fn media(w: u32) -> Option<Op> {
    let (rn, rd, rm) = (reg(w, 16), reg(w, 12), reg(w, 0));
    let (op1, op2) = (bits(w, 20, 5), bits(w, 5, 3));
    Some(match op1 {
        0..=7 => {
            let kind = match op1 {
                1..=3 => op1 - 1,
                5..=7 => op1 - 2,
                _ => return None,
            };
            // Sums of halves, both kinds of crossed halves, differences of halves, sums and differences of bytes.
            Op::Parallel { kind: kind as u8, what: op2 as u8, rd, rn, rm }
        }
        8 if op2 & 1 == 0 => {
            let top = bit(w, 6);
            Op::Pack { rd, rn, rm, by: by(if top { 2 } else { 0 }, bits(w, 7, 5)), top }
        }
        8 if op2 == 5 => Op::SelectBytes { rd, rn, rm },
        10 | 11 | 14 | 15 if op2 & 1 == 0 => {
            let signed = op1 & 4 == 0;
            let by = by(if bit(w, 6) { 2 } else { 0 }, bits(w, 7, 5));
            Op::Saturate { signed, rd, rn: rm, bits: bits(w, 16, 5) as u8 + signed as u8, by }
        }
        10 | 14 if op2 == 1 => {
            let signed = op1 == 10;
            Op::SaturateTwo { signed, rd, rn: rm, bits: bits(w, 16, 4) as u8 + signed as u8 }
        }
        8 | 12 if op2 == 3 => Op::ExtendTwo { signed: op1 == 8, rd, rn: some(rn), rm, turn: bits(w, 10, 2) as u8 * 8 },
        10 | 11 | 14 | 15 if op2 == 3 => {
            Op::Extend { signed: op1 & 4 == 0, half: op1 & 1 != 0, rd, rn: some(rn), rm, turn: bits(w, 10, 2) as u8 * 8 }
        }
        11 if op2 == 1 => Op::Reverse { rd, rm },
        11 if op2 == 5 => Op::ReverseHalves { rd, rm },
        15 if op2 == 1 => Op::ReverseBits { rd, rm },
        15 if op2 == 5 => Op::ReverseSigned { rd, rm },
        // Products have their registers in other places.
        16..=23 => {
            let (rd, ra, rm, rn) = (reg(w, 16), reg(w, 12), reg(w, 8), reg(w, 0));
            match (op1, op2) {
                (16, 0..=3) => Op::MulDual { rd, rn, rm, ra: some(ra), swap: op2 & 1 != 0, sub: op2 & 2 != 0 },
                (17, 0) => Op::Divide { signed: true, rd, rn, rm },
                (19, 0) => Op::Divide { signed: false, rd, rn, rm },
                (20, 0..=3) => Op::MulDualLong { lo: ra, hi: rd, rn, rm, swap: op2 & 1 != 0, sub: op2 & 2 != 0 },
                (21, 0 | 1) => Op::MulTop { rd, rn, rm, ra: some(ra), round: op2 & 1 != 0, sub: false },
                (21, 6 | 7) => Op::MulTop { rd, rn, rm, ra: some(ra), round: op2 & 1 != 0, sub: true },
                _ => return None,
            }
        }
        24 if op2 == 0 => Op::Differences { rd: reg(w, 16), rn: rm, rm: reg(w, 8), ra: some(reg(w, 12)) },
        26 | 27 | 30 | 31 if op2 & 3 == 2 => {
            Op::Field { signed: op1 < 28, rd, rn: rm, lsb: bits(w, 7, 5) as u8, width: bits(w, 16, 5) as u8 + 1 }
        }
        28 | 29 if op2 & 3 == 0 => {
            let (lsb, last) = (bits(w, 7, 5) as u8, bits(w, 16, 5) as u8);
            Op::Insert { rd, rn: some(rm), lsb, width: (last + 1).checked_sub(lsb).filter(|&n| n != 0)? }
        }
        _ => return None,
    })
}
