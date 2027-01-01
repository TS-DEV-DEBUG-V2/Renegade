// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/thumb.rs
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


//! Reads Thumb instructions of two bytes. They mean the same as some ARM instruction, and most of them change the flags,
//! except after an IT.

use super::arm::{bit, bits, by, many, shift};
use super::op::{By, Data, Decoded, Offset, Op, Source, ALWAYS};
use super::words::{Index, Way};

const SP: u8 = 13;
const PC: u8 = 15;

fn low(w: u32, at: u32) -> u8 {
    bits(w, at, 3) as u8
}

fn data(op: Data, set: bool, rd: u8, rn: u8, source: Source) -> Op {
    Op::Data { op, set, rd, rn, source }
}

fn plain(rm: u8) -> Source {
    Source::Reg(rm, By::Nothing)
}

fn imm(v: u32) -> Source {
    Source::Imm(v, None)
}

fn memory(way: Way, size: u8, rt: u8, rn: u8, offset: Offset) -> Op {
    Op::Memory { way, size, rt, rn, offset, index: Index::Offset }
}

fn way(load: bool) -> Way {
    if load { Way::Load } else { Way::Store }
}

/// `in_it` is whether an IT came before, as then these do not touch the flags.
pub fn decode(w: u32, pc: u32, in_it: bool) -> Decoded {
    let (op, cond) = read(w, pc, !in_it).unwrap_or((Op::Undefined, ALWAYS));
    Decoded { op, cond, size: 2 }
}

fn read(w: u32, pc: u32, set: bool) -> Option<(Op, u8)> {
    use Data::*;
    let (d, n, m) = (low(w, 0), low(w, 3), low(w, 6));
    let aligned = pc.wrapping_add(4) & !3;
    let op = match bits(w, 11, 5) {
        kind @ 0..=2 => data(Mov, set, d, 0, Source::Reg(n, by(kind, bits(w, 6, 5)))),
        3 => {
            let source = if bit(w, 10) { imm(m as u32) } else { plain(m) };
            data(if bit(w, 9) { Sub } else { Add }, set, d, n, source)
        }
        4 => data(Mov, set, low(w, 8), 0, imm(bits(w, 0, 8))),
        5 => data(Cmp, true, 0, low(w, 8), imm(bits(w, 0, 8))),
        6 => data(Add, set, low(w, 8), low(w, 8), imm(bits(w, 0, 8))),
        7 => data(Sub, set, low(w, 8), low(w, 8), imm(bits(w, 0, 8))),
        8 if !bit(w, 10) => {
            let simple = |op| data(op, set, d, d, plain(n));
            let shifted = |kind| data(Mov, set, d, 0, Source::Shifted(d, shift(kind), n));
            match bits(w, 6, 4) {
                0 => simple(And),
                1 => simple(Eor),
                2 => shifted(0),
                3 => shifted(1),
                4 => shifted(2),
                5 => simple(Adc),
                6 => simple(Sbc),
                7 => shifted(3),
                8 => data(Tst, true, 0, d, plain(n)),
                9 => data(Rsb, set, d, n, imm(0)),
                10 => data(Cmp, true, 0, d, plain(n)),
                11 => data(Cmn, true, 0, d, plain(n)),
                12 => simple(Orr),
                13 => Op::Mul { set, sub: false, rd: d, rn: d, rm: n, ra: None },
                14 => simple(Bic),
                _ => data(Mvn, set, d, 0, plain(n)),
            }
        }
        8 => {
            let (d, m) = (d | (bit(w, 7) as u8) << 3, bits(w, 3, 4) as u8);
            match bits(w, 8, 2) {
                0 => data(Add, false, d, d, plain(m)),
                1 => data(Cmp, true, 0, d, plain(m)),
                2 => data(Mov, false, d, 0, plain(m)),
                _ => Op::BranchReg { link: bit(w, 7), rm: m },
            }
        }
        9 => memory(Way::Load, 2, low(w, 8), PC, Offset::Imm(bits(w, 0, 8) as i32 * 4)),
        10 | 11 => {
            let (way, size) = [
                (Way::Store, 2), (Way::Store, 1), (Way::Store, 0), (Way::LoadSigned, 0),
                (Way::Load, 2), (Way::Load, 1), (Way::Load, 0), (Way::LoadSigned, 1),
            ][bits(w, 9, 3) as usize];
            memory(way, size, d, n, Offset::Reg { rm: m, sub: false, by: By::Nothing })
        }
        op @ 12..=17 => {
            let size = [2, 0, 1][(op as usize - 12) / 2];
            memory(way(op & 1 != 0), size, d, n, Offset::Imm((bits(w, 6, 5) << size) as i32))
        }
        op @ (18 | 19) => memory(way(op & 1 != 0), 2, low(w, 8), SP, Offset::Imm(bits(w, 0, 8) as i32 * 4)),
        20 => Op::Address { rd: low(w, 8), value: aligned + bits(w, 0, 8) * 4 },
        21 => data(Add, false, low(w, 8), SP, imm(bits(w, 0, 8) * 4)),
        22 | 23 => return miscellaneous(w, pc),
        op @ (24 | 25) => {
            let (rn, list, load) = (low(w, 8), bits(w, 0, 8) as u16, op & 1 != 0);
            // A base that is loaded as well keeps what it got.
            many(load, rn, list, true, false, !load || list >> rn & 1 == 0)
        }
        26 | 27 => match bits(w, 8, 4) {
            14 => Op::Undefined,
            15 => Op::Supervisor(bits(w, 0, 8)),
            cond => {
                let offset = (w << 24) as i32 >> 23;
                return Some((Op::Branch { link: false, target: pc.wrapping_add(4).wrapping_add(offset as u32) | 1 }, cond as u8));
            }
        },
        28 => {
            let offset = (w << 21) as i32 >> 20;
            Op::Branch { link: false, target: pc.wrapping_add(4).wrapping_add(offset as u32) | 1 }
        }
        _ => return None,
    };
    Some((op, ALWAYS))
}

fn miscellaneous(w: u32, pc: u32) -> Option<(Op, u8)> {
    let (d, m) = (low(w, 0), low(w, 3));
    let op = match bits(w, 8, 4) {
        0 => {
            let op = if bit(w, 7) { Data::Sub } else { Data::Add };
            data(op, false, SP, SP, imm(bits(w, 0, 7) * 4))
        }
        1 | 3 | 9 | 11 => {
            let offset = (bit(w, 9) as u32) << 6 | bits(w, 3, 5) << 1;
            Op::BranchZero { nonzero: bit(w, 11), rn: d, target: pc.wrapping_add(4 + offset) | 1 }
        }
        2 => Op::Extend { signed: !bit(w, 7), half: !bit(w, 6), rd: d, rn: None, rm: m, turn: 0 },
        4 | 5 => many(false, SP, bits(w, 0, 8) as u16 | (bit(w, 8) as u16) << 14, false, true, true),
        12 | 13 => many(true, SP, bits(w, 0, 8) as u16 | (bit(w, 8) as u16) << 15, true, false, true),
        10 => match bits(w, 6, 2) {
            0 => Op::Reverse { rd: d, rm: m },
            1 => Op::ReverseHalves { rd: d, rm: m },
            3 => Op::ReverseSigned { rd: d, rm: m },
            _ => return None,
        },
        14 => Op::Breakpoint(bits(w, 0, 8) as u16),
        15 if bits(w, 0, 4) != 0 => Op::IfThen(w as u8),
        15 => Op::Nop,
        _ => return None,
    };
    Some((op, ALWAYS))
}
