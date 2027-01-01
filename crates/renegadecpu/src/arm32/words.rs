// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/words.rs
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


//! ARM64 instructions as numbers. 32-bit code is turned into these, so that everything that runs ARM64 can run it too.

use crate::decode::{logical_imm, Shift};

pub const ZR: u8 = 31;

fn r(at: u32, reg: u8) -> u32 {
    (reg as u32) << at
}

fn size(wide: bool) -> u32 {
    (wide as u32) << 31
}

fn kind(shift: Shift) -> u32 {
    shift as u32
}

pub fn add_imm(wide: bool, sub: bool, set: bool, rd: u8, rn: u8, imm: u32) -> u32 {
    let (imm, high) = if imm < 4096 { (imm, 0) } else { (imm >> 12, 1) };
    debug_assert!(imm < 4096);
    size(wide) | (sub as u32) << 30 | (set as u32) << 29 | 0x1100_0000 | high << 22 | imm << 10 | r(5, rn) | r(0, rd)
}

/// Whether `add_imm` can hold it.
pub fn is_add_imm(v: u32) -> bool {
    v < 4096 || v & 0xfff == 0 && v < 1 << 24
}

pub fn add(wide: bool, sub: bool, set: bool, rd: u8, rn: u8, rm: u8, shift: Shift, amount: u8) -> u32 {
    size(wide) | (sub as u32) << 30 | (set as u32) << 29 | 0x0b00_0000 | kind(shift) << 22 | r(16, rm) | r(10, amount) | r(5, rn) | r(0, rd)
}

pub fn add_carry(sub: bool, set: bool, rd: u8, rn: u8, rm: u8) -> u32 {
    (sub as u32) << 30 | (set as u32) << 29 | 0x1a00_0000 | r(16, rm) | r(5, rn) | r(0, rd)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Bits { And, Orr, Eor, Ands }

pub fn logic(wide: bool, op: Bits, invert: bool, rd: u8, rn: u8, rm: u8, shift: Shift, amount: u8) -> u32 {
    size(wide) | (op as u32) << 29 | 0x0a00_0000 | kind(shift) << 22 | (invert as u32) << 21 | r(16, rm) | r(10, amount) | r(5, rn) | r(0, rd)
}

/// `None` if the instruction has no room for this number.
pub fn logic_imm(op: Bits, rd: u8, rn: u8, v: u32) -> Option<u32> {
    if v == 0 || v == u32::MAX {
        return None;
    }
    // The pattern repeats after 2, 4, 8, 16 or 32 bits, and is a rotated row of ones.
    let width = [2u32, 4, 8, 16, 32].into_iter().find(|&w| w == 32 || v == v.rotate_right(w))?;
    let ones = v.count_ones() * width / 32;
    let imms = (!(width * 2 - 1) & 0x3f) | (ones - 1);
    let immr = (0..width).find(|&immr| logical_imm(false, 0, immr, imms) == Some(v as u64))?;
    Some((op as u32) << 29 | 0x1200_0000 | immr << 16 | imms << 10 | r(5, rn) | r(0, rd))
}

pub fn mov(rd: u8, rm: u8) -> u32 {
    logic(false, Bits::Orr, false, rd, ZR, rm, Shift::Lsl, 0)
}

pub fn movz(rd: u8, imm: u16, high: bool) -> u32 {
    0x5280_0000 | (high as u32) << 21 | (imm as u32) << 5 | r(0, rd)
}

pub fn movn(rd: u8, imm: u16) -> u32 {
    0x1280_0000 | (imm as u32) << 5 | r(0, rd)
}

pub fn movk(rd: u8, imm: u16, high: bool) -> u32 {
    0x7280_0000 | (high as u32) << 21 | (imm as u32) << 5 | r(0, rd)
}

#[derive(Clone, Copy)]
pub enum Field { Signed, Insert, Unsigned }

pub fn bitfield(wide: bool, kind: Field, rd: u8, rn: u8, immr: u8, imms: u8) -> u32 {
    size(wide) | (kind as u32) << 29 | 0x1300_0000 | (wide as u32) << 22 | r(16, immr) | r(10, imms) | r(5, rn) | r(0, rd)
}

/// `width` bits from `lsb`.
pub fn take(wide: bool, signed: bool, rd: u8, rn: u8, lsb: u8, width: u8) -> u32 {
    bitfield(wide, if signed { Field::Signed } else { Field::Unsigned }, rd, rn, lsb, lsb + width - 1)
}

/// Puts the lowest `width` bits of `rn` at `lsb`.
pub fn insert(wide: bool, rd: u8, rn: u8, lsb: u8, width: u8) -> u32 {
    let bits = if wide { 64 } else { 32 };
    bitfield(wide, Field::Insert, rd, rn, (bits - lsb) % bits, width - 1)
}

pub fn shift_right(wide: bool, signed: bool, rd: u8, rn: u8, amount: u8) -> u32 {
    take(wide, signed, rd, rn, amount, if wide { 64 } else { 32 } - amount)
}

pub fn shift_left(wide: bool, rd: u8, rn: u8, amount: u8) -> u32 {
    let bits = if wide { 64 } else { 32 };
    bitfield(wide, Field::Unsigned, rd, rn, (bits - amount) % bits, bits - 1 - amount)
}

/// 32 bits of `rn` and `rm` after each other, from `lsb` of `rm`.
pub fn extract(rd: u8, rn: u8, rm: u8, lsb: u8) -> u32 {
    0x1380_0000 | r(16, rm) | r(10, lsb) | r(5, rn) | r(0, rd)
}

pub fn select(rd: u8, rn: u8, rm: u8, cond: u8) -> u32 {
    0x1a80_0000 | r(16, rm) | r(12, cond) | r(5, rn) | r(0, rd)
}

/// RBIT 0, REV16 1, REV 2, CLZ 4.
pub fn unary(op: u32, rd: u8, rn: u8) -> u32 {
    0x5ac0_0000 | op << 10 | r(5, rn) | r(0, rd)
}

pub fn divide(signed: bool, rd: u8, rn: u8, rm: u8) -> u32 {
    0x1ac0_0800 | (signed as u32) << 10 | r(16, rm) | r(5, rn) | r(0, rd)
}

pub fn mul_add(sub: bool, rd: u8, rn: u8, rm: u8, ra: u8) -> u32 {
    0x1b00_0000 | (sub as u32) << 15 | r(16, rm) | r(10, ra) | r(5, rn) | r(0, rd)
}

/// 64 bits from 32 bits times 32 bits.
pub fn mul_add_long(signed: bool, sub: bool, rd: u8, rn: u8, rm: u8, ra: u8) -> u32 {
    0x9b20_0000 | (!signed as u32) << 23 | (sub as u32) << 15 | r(16, rm) | r(10, ra) | r(5, rn) | r(0, rd)
}

pub fn crc(size: u32, castagnoli: bool, rd: u8, rn: u8, rm: u8) -> u32 {
    0x1ac0_4000 | (castagnoli as u32) << 12 | size << 10 | r(16, rm) | r(5, rn) | r(0, rd)
}

/// How a register goes to or comes from memory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way { Store, Load, LoadSigned }

fn access(vector: bool, size: u8, way: Way) -> u32 {
    // Vectors of 16 bytes have a place of their own.
    let (top, more) = if size == 4 { (0, 2) } else { (size as u32, 0) };
    let way = match way {
        Way::Store => 0,
        Way::Load => 1,
        Way::LoadSigned => 3,
    };
    top << 30 | 0x3800_0000 | (vector as u32) << 26 | (way | more) << 22
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Index { Offset, Before, After }

/// `None` if the offset has to be added before.
pub fn memory(vector: bool, size: u8, way: Way, rt: u8, rn: u8, offset: i32, index: Index) -> Option<u32> {
    let word = access(vector, size, way) | r(5, rn) | r(0, rt);
    let scaled = offset >> size;
    if index == Index::Offset && (0..4096).contains(&scaled) && scaled << size == offset {
        return Some(word | 1 << 24 | (scaled as u32) << 10);
    }
    let how = match index {
        Index::Offset => 0,
        Index::After => 1,
        Index::Before => 3,
    };
    (-256..256).contains(&offset).then_some(word | (offset as u32 & 0x1ff) << 12 | how << 10)
}

/// Two words in a row. `None` if the offset does not fit.
pub fn pair(load: bool, rt: u8, rt2: u8, rn: u8, offset: i32) -> Option<u32> {
    let fits = offset & 3 == 0 && (-256..256).contains(&offset);
    fits.then_some(0x2900_0000 | (load as u32) << 22 | ((offset >> 2) as u32 & 0x7f) << 15 | r(10, rt2) | r(5, rn) | r(0, rt))
}

pub fn load_exclusive(size: u32, rt: u8, rn: u8) -> u32 {
    size << 30 | 0x085f_7c00 | r(5, rn) | r(0, rt)
}

pub fn store_exclusive(size: u32, rs: u8, rt: u8, rn: u8) -> u32 {
    size << 30 | 0x0800_7c00 | r(16, rs) | r(5, rn) | r(0, rt)
}

pub fn store_release(size: u32, rt: u8, rn: u8) -> u32 {
    size << 30 | 0x089f_fc00 | r(5, rn) | r(0, rt)
}

pub const NOP: u32 = 0xd503_201f;
pub const BARRIER: u32 = 0xd503_3bbf;
pub const CLEAR_EXCLUSIVE: u32 = 0xd503_3f5f;
/// Not an instruction anywhere.
pub const UNDEFINED: u32 = 0;

pub fn supervisor(number: u16) -> u32 {
    0xd400_0001 | (number as u32) << 5
}

pub fn breakpoint(number: u16) -> u32 {
    0xd420_0000 | (number as u32) << 5
}

/// The names are those of the interpreter, like `interp::NZCV`.
pub fn read_system(rt: u8, name: u16) -> u32 {
    0xd530_0000 | (name as u32 & 0x7fff | 0x8000) << 5 & 0x1f_ffe0 | r(0, rt)
}

pub fn write_system(name: u16, rt: u8) -> u32 {
    0xd510_0000 | (name as u32) << 5 & 0x1f_ffe0 | r(0, rt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{decode, Inst, Logic, Operand};

    #[test]
    fn numbers_for_logic_are_found() {
        for v in [1, 0xff, 0xff00, 0x8000_0001, 0x5555_5555, 0x00ff_00ff, 0x7fff_ffff, 0xf0f0_f0f0, 0x000f_fff0] {
            let word = logic_imm(Bits::Eor, 3, 4, v).unwrap();
            let Inst::Logic { wide: false, kind: Logic::Eor, rd: 3, rn: 4, op: Operand::Imm(got), .. } = decode(word) else {
                panic!("{word:#x}")
            };
            assert_eq!(got, v as u64);
        }
        assert!([0, u32::MAX, 0x101, 0x1234].into_iter().all(|v| logic_imm(Bits::And, 0, 0, v).is_none()));
    }

    #[test]
    fn system_registers_keep_their_names() {
        let name = crate::interp::TPIDRRO;
        assert_eq!(decode(read_system(7, name)), Inst::ReadSystem { reg: name, rt: 7 });
        assert_eq!(decode(write_system(crate::interp::NZCV, 7)), Inst::WriteSystem { reg: crate::interp::NZCV, rt: 7 });
    }
}
