// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/float/mod.rs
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

//! Floating point and vector instructions, decoded and run in one go.
//!
//! Vectors are handled as lanes of raw bits. `size` is log2 of the bytes in a lane.

mod crypto;
mod real;

use crate::mem::Memory;
use crate::{Cpu, Flags, Stop};
use real::{double, single, Op, Round};
use std::cmp::Ordering;

const SATURATED: u32 = 1 << 27;

fn bits(w: u32, at: u32, len: u32) -> u32 {
    w >> at & ((1 << len) - 1)
}

fn bit(w: u32, at: u32) -> bool {
    w >> at & 1 != 0
}

fn reg(w: u32, at: u32) -> usize {
    bits(w, at, 5) as usize
}

fn mask(size: u32) -> u64 {
    u64::MAX >> (64 - (8 << size))
}

fn lane(v: u128, size: u32, i: u32) -> u64 {
    (v >> (i * (8 << size))) as u64 & mask(size)
}

fn with_lane(v: u128, size: u32, i: u32, x: u64) -> u128 {
    let at = i * (8 << size);
    v & !((mask(size) as u128) << at) | ((x & mask(size)) as u128) << at
}

fn build(size: u32, count: u32, mut f: impl FnMut(u32) -> u64) -> u128 {
    (0..count).fold(0, |v, i| with_lane(v, size, i, f(i)))
}

/// The value of a lane as a number.
fn number(v: u64, size: u32, signed: bool) -> i128 {
    if signed {
        let unused = 64 - (8 << size);
        ((v << unused) as i64 >> unused) as i128
    } else {
        v as i128
    }
}

fn all_ones(size: u32, condition: bool) -> u64 {
    if condition { mask(size) } else { 0 }
}

fn saturate(cpu: &mut Cpu, v: i128, size: u32, signed: bool) -> u64 {
    let width = 8 << size;
    let (low, high) = if signed { (-1i128 << (width - 1), (1i128 << (width - 1)) - 1) } else { (0, (1i128 << width) - 1) };
    if v < low || v > high {
        cpu.fpsr |= SATURATED;
    }
    v.clamp(low, high) as u64 & mask(size)
}

/// Shifts left, or right by a negative amount.
fn shift_number(v: i128, by: i32, round: bool) -> i128 {
    if by >= 0 {
        v << by.min(63)
    } else {
        // Anything past 100 has the same result.
        let by = (-by).min(100);
        (v + if round { 1 << (by - 1) } else { 0 }) >> by
    }
}

fn float_binary(op: Op, size: u32, a: u64, b: u64, fpcr: u32) -> u64 {
    if size == 3 { double::binary(op, a, b, fpcr) } else { single::binary(op, a as u32, b as u32, fpcr) as u64 }
}

fn float_mul_add(size: u32, a: u64, b: u64, c: u64, fpcr: u32) -> u64 {
    if size == 3 {
        double::mul_add(a, b, c, fpcr)
    } else {
        single::mul_add(a as u32, b as u32, c as u32, fpcr) as u64
    }
}

fn float_negate(size: u32, v: u64) -> u64 {
    if size == 3 { double::negate(v) } else { single::negate(v as u32) as u64 }
}

fn float_abs(size: u32, v: u64) -> u64 {
    v & mask(size) >> 1
}

fn float_compare(size: u32, a: u64, b: u64, fpcr: u32) -> Option<Ordering> {
    if size == 3 { double::compare(a, b, fpcr) } else { single::compare(a as u32, b as u32, fpcr) }
}

fn float_round(size: u32, v: u64, mode: Round, fpcr: u32) -> u64 {
    if size == 3 { double::round(v, mode, fpcr) } else { single::round(v as u32, mode, fpcr) as u64 }
}

fn float_sqrt(size: u32, v: u64, fpcr: u32) -> u64 {
    if size == 3 { double::sqrt(v, fpcr) } else { single::sqrt(v as u32, fpcr) as u64 }
}

fn to_int(size: u32, v: u64, mode: Round, fraction: u32, signed: bool, wide: bool, fpcr: u32) -> u64 {
    if size == 3 {
        double::to_int(v, mode, fraction, signed, wide, fpcr)
    } else {
        single::to_int(v as u32, mode, fraction, signed, wide, fpcr)
    }
}

fn from_int(size: u32, v: u64, fraction: u32, signed: bool) -> u64 {
    if size == 3 { double::from_int(v, fraction, signed) } else { single::from_int(v, fraction, signed) as u64 }
}

/// The 8-bit immediate of FMOV.
fn float_imm(size: u32, imm: u32) -> u64 {
    let (sign, exponent, fraction) = ((imm >> 7) as u64, bits(imm, 4, 3) as i32, (imm & 15) as f64);
    let exponent = (exponent & 3) + if exponent & 4 != 0 { -3 } else { 1 };
    let v = (1.0 + fraction / 16.0) * 2f64.powi(exponent);
    let v = if sign != 0 { -v } else { v };
    if size == 3 { v.to_bits() } else { (v as f32).to_bits() as u64 }
}

pub fn execute(cpu: &mut Cpu, mem: &Memory, w: u32) -> Result<(), Stop> {
    let done = if bits(w, 25, 5) == 0b00110 {
        structures(cpu, mem, w)?
    } else if bits(w, 24, 5) == 0b11110 && !bit(w, 30) && !bit(w, 29) {
        scalar(cpu, w)
    } else if bits(w, 24, 5) == 0b11111 && bits(w, 29, 3) == 0 {
        scalar_mul_add(cpu, w)
    } else {
        vector(cpu, w)
    };
    done.ok_or(Stop::Undefined(w))
}

/// What an instruction that only loads a constant puts in its register, if `w` is one.
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub(crate) fn constant(w: u32) -> Option<u128> {
    let mut cpu = Cpu::new(|| 0);
    if w & 0xff20_1fe0 == 0x1e20_1000 {
        scalar(&mut cpu, w)?;
    } else {
        // Odd modes below 12 also use the old value.
        let mode = bits(w, 12, 4);
        if w & 0x9ff8_0400 != 0x0f00_0400 || mode < 12 && mode & 1 != 0 {
            return None;
        }
        modified_immediate(&mut cpu, w)?;
    }
    Some(cpu.v[reg(w, 0)])
}

// Scalar floating point.

fn scalar_size(w: u32) -> Option<u32> {
    [Some(2), Some(3), None, None][bits(w, 22, 2) as usize]
}

fn compare_flags(order: Option<Ordering>) -> Flags {
    Flags::from_nzcv(match order {
        Some(Ordering::Less) => 0b1000,
        Some(Ordering::Equal) => 0b0110,
        Some(Ordering::Greater) => 0b0010,
        None => 0b0011,
    })
}

fn scalar(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (rd, rn, rm) = (reg(w, 0), reg(w, 5), reg(w, 16));
    if !bit(w, 21) || bits(w, 10, 6) == 0 {
        return scalar_int(cpu, w);
    }
    if bit(w, 31) {
        return None;
    }
    if bits(w, 10, 5) == 0b10000 && bits(w, 17, 4) == 0b0001 || (bits(w, 10, 5) == 0b10000 && bits(w, 22, 2) == 3) {
        return scalar_precision(cpu, w);
    }
    let size = scalar_size(w)?;
    let (a, b) = (lane(cpu.v[rn], size, 0), lane(cpu.v[rm], size, 0));
    let fpcr = cpu.fpcr;
    let r = match bits(w, 10, 2) {
        1 => {
            let taken = cpu.flags.holds(bits(w, 12, 4) as u8);
            let order = float_compare(size, a, b, fpcr);
            cpu.flags = if taken { compare_flags(order) } else { Flags::from_nzcv(bits(w, 0, 4)) };
            return Some(());
        }
        2 => match bits(w, 12, 4) {
            0 => float_binary(Op::Mul, size, a, b, fpcr),
            1 => float_binary(Op::Div, size, a, b, fpcr),
            2 => float_binary(Op::Add, size, a, b, fpcr),
            3 => float_binary(Op::Sub, size, a, b, fpcr),
            4 => float_binary(Op::Max, size, a, b, fpcr),
            5 => float_binary(Op::Min, size, a, b, fpcr),
            6 => float_binary(Op::MaxNum, size, a, b, fpcr),
            7 => float_binary(Op::MinNum, size, a, b, fpcr),
            8 => float_negate(size, float_binary(Op::Mul, size, a, b, fpcr)),
            _ => return None,
        },
        3 => if cpu.flags.holds(bits(w, 12, 4) as u8) { a } else { b },
        _ if bit(w, 12) => float_imm(size, bits(w, 13, 8)),
        _ if bit(w, 13) => {
            let b = if bit(w, 3) { 0 } else { b };
            cpu.flags = compare_flags(float_compare(size, a, b, fpcr));
            return Some(());
        }
        _ if bit(w, 14) => match bits(w, 15, 6) {
            0 => a,
            1 => float_abs(size, a),
            2 => float_negate(size, a),
            3 => float_sqrt(size, a, fpcr),
            8 => float_round(size, a, Round::Even, fpcr),
            9 => float_round(size, a, Round::Up, fpcr),
            10 => float_round(size, a, Round::Down, fpcr),
            11 => float_round(size, a, Round::Zero, fpcr),
            12 => float_round(size, a, Round::Away, fpcr),
            14 | 15 => float_round(size, a, Round::current(fpcr), fpcr),
            _ => return None,
        },
        _ => return None,
    };
    cpu.v[rd] = r as u128;
    Some(())
}

/// FCVT between half, single and double.
fn scalar_precision(cpu: &mut Cpu, w: u32) -> Option<()> {
    let v = cpu.v[reg(w, 5)];
    let fpcr = cpu.fpcr;
    // To the same size is no instruction.
    if bits(w, 22, 2) == bits(w, 15, 2) {
        return None;
    }
    let v = match bits(w, 22, 2) {
        0 => real::widen(v as u32, fpcr),
        1 => v as u64,
        3 => real::half_to_double(v as u16, fpcr),
        _ => return None,
    };
    cpu.v[reg(w, 0)] = match bits(w, 15, 6) {
        4 => real::narrow(v, fpcr) as u128,
        5 => v as u128,
        7 => real::double_to_half(v, fpcr) as u128,
        _ => return None,
    };
    Some(())
}

/// Between general and vector registers, with or without conversion.
fn scalar_int(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (rd, rn) = (reg(w, 0), reg(w, 5));
    let wide = bit(w, 31);
    let (mode, opcode) = (bits(w, 19, 2), bits(w, 16, 3));
    let fixed = !bit(w, 21);
    let fraction = if fixed { 64 - bits(w, 10, 6) } else { 0 };
    let int_size = if wide { 3 } else { 2 };
    if !fixed && matches!(opcode, 6 | 7) {
        // FMOV
        match (wide, bits(w, 22, 2), mode, opcode) {
            (false, 0, 0, 6) => cpu.set(rd as u8, cpu.v[rn] as u32 as u64),
            (true, 1, 0, 6) => cpu.set(rd as u8, cpu.v[rn] as u64),
            (true, 2, 1, 6) => cpu.set(rd as u8, (cpu.v[rn] >> 64) as u64),
            (false, 0, 0, 7) => cpu.v[rd] = cpu.r(rn as u8) as u32 as u128,
            (true, 1, 0, 7) => cpu.v[rd] = cpu.r(rn as u8) as u128,
            (true, 2, 1, 7) => cpu.v[rd] = with_lane(cpu.v[rd], 3, 1, cpu.r(rn as u8)),
            _ => return None,
        }
        return Some(());
    }
    let size = scalar_size(w)?;
    let signed = opcode & 1 == 0;
    match opcode {
        2 | 3 if mode == 0 || (fixed && mode == 0) => {
            let v = number(cpu.r(rn as u8) & mask(int_size), int_size, signed) as u64;
            cpu.v[rd] = from_int(size, v, fraction, signed) as u128;
        }
        0 | 1 | 4 | 5 => {
            let mode = match (opcode, mode) {
                (4 | 5, 0) if !fixed => Round::Away,
                (4 | 5, _) => return None,
                (_, 3) => Round::Zero,
                _ if fixed => return None,
                (_, 0) => Round::Even,
                (_, 1) => Round::Up,
                _ => Round::Down,
            };
            let v = to_int(size, lane(cpu.v[rn], size, 0), mode, fraction, signed, wide, cpu.fpcr);
            cpu.set(rd as u8, v);
        }
        _ => return None,
    }
    Some(())
}

fn scalar_mul_add(cpu: &mut Cpu, w: u32) -> Option<()> {
    let size = scalar_size(w)?;
    let get = |at| lane(cpu.v[reg(w, at)], size, 0);
    let (mut n, m, mut a) = (get(5), get(16), get(10));
    let (o1, o0) = (bit(w, 21), bit(w, 15));
    // fmadd a + nm, fmsub a - nm, fnmadd -a - nm, fnmsub -a + nm
    if o1 {
        a = float_negate(size, a);
    }
    if o1 != o0 {
        n = float_negate(size, n);
    }
    cpu.v[reg(w, 0)] = float_mul_add(size, a, n, m, cpu.fpcr) as u128;
    Some(())
}

// Vectors.

fn vector(cpu: &mut Cpu, w: u32) -> Option<()> {
    match (w & 0xffff_0c00, w & 0xffe0_8c00) {
        (0x4e28_0800, _) => return crypto::aes(cpu, w),
        (0x5e28_0800, _) => return crypto::sha_two(cpu, w),
        (_, 0x5e00_0000) => return crypto::sha_three(cpu, w),
        _ => {}
    }
    let scalar = bit(w, 28) && bit(w, 30);
    if bit(w, 31) || (bit(w, 28) && !scalar) {
        return None;
    }
    if !bit(w, 24) {
        if !scalar && !bit(w, 21) && !bit(w, 15) && !bit(w, 10) {
            return match (bit(w, 29), bit(w, 11)) {
                (true, _) => extract(cpu, w),
                (false, false) => table(cpu, w),
                (false, true) => permute(cpu, w),
            };
        }
        if bits(w, 21, 3) == 0 && !bit(w, 15) && bit(w, 10) {
            return copy(cpu, w, scalar);
        }
        if !bit(w, 21) {
            return None;
        }
        return match bits(w, 10, 2) {
            1 | 3 => three_same(cpu, w, scalar),
            0 => three_different(cpu, w, scalar),
            _ => match bits(w, 17, 4) {
                0b0000 => two_registers(cpu, w, scalar),
                0b1000 if scalar => scalar_pairwise(cpu, w),
                0b1000 => across(cpu, w),
                _ => None,
            },
        };
    }
    if !bit(w, 10) {
        by_element(cpu, w, scalar)
    } else if bit(w, 23) {
        None
    } else if bits(w, 19, 4) != 0 {
        shift_immediate(cpu, w, scalar)
    } else if !scalar {
        modified_immediate(cpu, w)
    } else {
        None
    }
}

/// How many lanes the instruction works on.
fn lanes(w: u32, size: u32, scalar: bool) -> Option<u32> {
    match (scalar, bit(w, 30), size) {
        (true, ..) => Some(1),
        (_, false, 3) => None,
        (_, q, _) => Some((8 << q as u32) >> size),
    }
}

fn three_same(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, u, opcode) = (reg(w, 0), bit(w, 29), bits(w, 11, 5));
    let (n, m, d) = (cpu.v[reg(w, 5)], cpu.v[reg(w, 16)], cpu.v[rd]);
    let mut size = bits(w, 22, 2);
    if opcode >= 0x18 {
        return three_same_float(cpu, w, scalar);
    }
    if opcode == 3 {
        if scalar {
            return None;
        }
        let r = match (u, size) {
            (false, 0) => n & m,
            (false, 1) => n & !m,
            (false, 2) => n | m,
            (false, _) => n | !m,
            (true, 0) => n ^ m,
            (true, 1) => (d & n) | (!d & m),
            (true, 2) => (d & !m) | (n & m),
            (true, _) => (d & m) | (n & !m),
        };
        cpu.v[rd] = if bit(w, 30) { r } else { r as u64 as u128 };
        return Some(());
    }
    let saturating = matches!(opcode, 1 | 5 | 9 | 0xb | 0x16);
    if scalar && !saturating && size != 3 || opcode == 0x16 && !matches!(size, 1 | 2) {
        return None;
    }
    let count = lanes(w, size, scalar)?;
    if matches!(opcode, 0x14 | 0x15 | 0x17) {
        // Pairs from Rn, then from Rm.
        let r = build(size, count, |i| {
            let (from, i) = if i < count / 2 { (n, i) } else { (m, i - count / 2) };
            let (a, b) = (lane(from, size, i * 2), lane(from, size, i * 2 + 1));
            let (x, y) = (number(a, size, !u), number(b, size, !u));
            match opcode {
                0x14 => x.max(y) as u64,
                0x15 => x.min(y) as u64,
                _ => a.wrapping_add(b),
            }
        });
        cpu.v[rd] = r;
        return Some(());
    }
    if opcode == 0x13 && u {
        if size != 0 {
            return None;
        }
        size = 0;
    }
    let mut r = 0;
    for i in 0..count {
        let (a, b, c) = (lane(n, size, i), lane(m, size, i), lane(d, size, i));
        let (x, y) = (number(a, size, !u), number(b, size, !u));
        let by = b as i8 as i32;
        let width = 8 << size;
        let v = match opcode {
            0 => ((x + y) >> 1) as u64,
            1 => saturate(cpu, x + y, size, !u),
            2 => ((x + y + 1) >> 1) as u64,
            4 => ((x - y) >> 1) as u64,
            5 => saturate(cpu, x - y, size, !u),
            6 => all_ones(size, x > y),
            7 => all_ones(size, x >= y),
            8 | 0xa if by >= width => 0,
            8 | 0xa => shift_number(x, by, opcode == 0xa) as u64,
            // Too far to compute, but any bit saturates.
            9 | 0xb if by >= width && x != 0 => saturate(cpu, if x < 0 { -1 << 100 } else { 1 << 100 }, size, !u),
            9 | 0xb => saturate(cpu, shift_number(x, by, opcode == 0xb), size, !u),
            0xc => x.max(y) as u64,
            0xd => x.min(y) as u64,
            0xe => (x - y).unsigned_abs() as u64,
            0xf => c.wrapping_add((x - y).unsigned_abs() as u64),
            0x10 if u => a.wrapping_sub(b),
            0x10 => a.wrapping_add(b),
            0x11 if u => all_ones(size, a == b),
            0x11 => all_ones(size, a & b != 0),
            0x12 if u => c.wrapping_sub(a.wrapping_mul(b)),
            0x12 => c.wrapping_add(a.wrapping_mul(b)),
            0x13 if u => carryless(a, b) as u64,
            0x13 => a.wrapping_mul(b),
            0x16 => doubling_high(cpu, a, b, size, u),
            _ => return None,
        };
        r = with_lane(r, size, i, v);
    }
    cpu.v[rd] = r;
    Some(())
}

fn doubling_high(cpu: &mut Cpu, a: u64, b: u64, size: u32, round: bool) -> u64 {
    let width = 8 << size;
    let product = number(a, size, true) * number(b, size, true) * 2;
    saturate(cpu, (product + if round { 1 << (width - 1) } else { 0 }) >> width, size, true)
}

fn carryless(a: u64, b: u64) -> u128 {
    (0..64).filter(|i| b >> i & 1 != 0).fold(0, |r, i| r ^ (a as u128) << i)
}

fn three_same_float(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, u, a, opcode) = (reg(w, 0), bit(w, 29), bit(w, 23), bits(w, 11, 5));
    let (n, m, d) = (cpu.v[reg(w, 5)], cpu.v[reg(w, 16)], cpu.v[rd]);
    let size = 2 + bits(w, 22, 1);
    let count = lanes(w, size, scalar)?;
    let fpcr = cpu.fpcr;
    let pair = match (opcode, u) {
        (0x18, true) => Some(if a { Op::MinNum } else { Op::MaxNum }),
        (0x1a, true) if !a => Some(Op::Add),
        (0x1e, true) => Some(if a { Op::Min } else { Op::Max }),
        _ => None,
    };
    if let Some(op) = pair {
        if scalar {
            return None;
        }
        cpu.v[rd] = build(size, count, |i| {
            let (from, i) = if i < count / 2 { (n, i) } else { (m, i - count / 2) };
            float_binary(op, size, lane(from, size, i * 2), lane(from, size, i * 2 + 1), fpcr)
        });
        return Some(());
    }
    let mut r = 0;
    for i in 0..count {
        let (x, y) = (lane(n, size, i), lane(m, size, i));
        let binary = |op| float_binary(op, size, x, y, fpcr);
        let compare = |x, y| float_compare(size, x, y, fpcr);
        let v = match (opcode, u, a) {
            (0x18, false, false) => binary(Op::MaxNum),
            (0x18, false, true) => binary(Op::MinNum),
            (0x19, false, false) => float_mul_add(size, lane(d, size, i), x, y, fpcr),
            (0x19, false, true) => float_mul_add(size, lane(d, size, i), float_negate(size, x), y, fpcr),
            (0x1a, false, false) => binary(Op::Add),
            (0x1a, false, true) => binary(Op::Sub),
            (0x1a, true, true) => binary(Op::AbsDiff),
            (0x1b, false, false) => binary(Op::MulX),
            (0x1b, true, false) => binary(Op::Mul),
            (0x1c, false, false) => all_ones(size, compare(x, y) == Some(Ordering::Equal)),
            (0x1c, true, false) => all_ones(size, compare(x, y).is_some_and(Ordering::is_ge)),
            (0x1c, true, true) => all_ones(size, compare(x, y).is_some_and(Ordering::is_gt)),
            (0x1d, true, _) => {
                let order = compare(float_abs(size, x), float_abs(size, y));
                all_ones(size, order.is_some_and(if a { Ordering::is_gt } else { Ordering::is_ge }))
            }
            (0x1e, false, false) => binary(Op::Max),
            (0x1e, false, true) => binary(Op::Min),
            (0x1f, false, false) => binary(Op::RecipStep),
            (0x1f, false, true) => binary(Op::SqrtStep),
            (0x1f, true, false) => binary(Op::Div),
            _ => return None,
        };
        r = with_lane(r, size, i, v);
    }
    cpu.v[rd] = r;
    Some(())
}

/// Instructions whose result lanes are wider or narrower than the operands.
fn three_different(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, u, opcode, size) = (reg(w, 0), bit(w, 29), bits(w, 12, 4), bits(w, 22, 2));
    let (n, m, d) = (cpu.v[reg(w, 5)], cpu.v[reg(w, 16)], cpu.v[rd]);
    let high = bit(w, 30) && !scalar;
    let half = |v: u128| if high { v >> 64 } else { v };
    if opcode == 0xe {
        let (a, b) = (half(n), half(m));
        cpu.v[rd] = match size {
            0 => (0..8).fold(0, |r, i| r | carryless(lane(a, 0, i), lane(b, 0, i)) << (i * 16)),
            3 => carryless(a as u64, b as u64),
            _ => return None,
        };
        return Some(());
    }
    if size == 3 {
        return None;
    }
    let doubling = matches!(opcode, 9 | 0xb | 0xd);
    if scalar && !doubling || doubling && (u || size == 0) {
        return None;
    }
    let count = if scalar { 1 } else { 8 >> size };
    if matches!(opcode, 4 | 6) {
        let width = 8 << size;
        let round = if u { 1u64 << (width - 1) } else { 0 };
        let r = build(size, count, |i| {
            let (a, b) = (lane(n, size + 1, i), lane(m, size + 1, i));
            (if opcode == 4 { a.wrapping_add(b) } else { a.wrapping_sub(b) }).wrapping_add(round) >> width
        });
        write_narrow(cpu, rd, high, r);
        return Some(());
    }
    let mut r = 0;
    for i in 0..count {
        let x = number(lane(half(n), size, i), size, !u);
        let y = number(lane(half(m), size, i), size, !u);
        let wide_n = lane(n, size + 1, i) as i128;
        let acc = lane(d, size + 1, i) as i128;
        let v = match opcode {
            0 => x + y,
            1 => wide_n + y,
            2 => x - y,
            3 => wide_n - y,
            5 => acc + (x - y).abs(),
            7 => (x - y).abs(),
            8 => acc + x * y,
            0xa => acc - x * y,
            0xc => x * y,
            _ => {
                let product = saturate(cpu, x * y * 2, size + 1, true);
                doubling_accumulate(cpu, opcode, acc as u64, product, size + 1)?
            }
        };
        r = with_lane(r, size + 1, i, v as u64);
    }
    cpu.v[rd] = r;
    Some(())
}

/// The last step of SQDMLAL (9 and 3), SQDMLSL (0xb and 7) and SQDMULL (0xd and 0xb by element).
fn doubling_accumulate(cpu: &mut Cpu, opcode: u32, acc: u64, product: u64, size: u32) -> Option<i128> {
    let (acc, value) = (number(acc, size, true), number(product, size, true));
    Some(match opcode {
        9 => saturate(cpu, acc + value, size, true) as i128,
        0xb => saturate(cpu, acc - value, size, true) as i128,
        0xd => value,
        _ => return None,
    })
}

/// The "2" forms fill the upper half and keep the lower one.
fn write_narrow(cpu: &mut Cpu, rd: usize, high: bool, v: u128) {
    cpu.v[rd] = if high { cpu.v[rd] as u64 as u128 | v << 64 } else { v as u64 as u128 };
}

fn two_registers(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, u, opcode, size) = (reg(w, 0), bit(w, 29), bits(w, 12, 5), bits(w, 22, 2));
    let (n, d) = (cpu.v[reg(w, 5)], cpu.v[rd]);
    let high = bit(w, 30) && !scalar;
    let full = if bit(w, 30) { 16 } else { 8 };
    if opcode >= 0xc && !matches!(opcode, 0x12..=0x14) {
        return two_registers_float(cpu, w, scalar);
    }
    match opcode {
        0..=2 | 4..=6 if scalar => return None,
        0 | 1 => {
            // Reverses the lanes within containers of 8, 4 or 2 bytes.
            let container = if opcode == 1 { 1 } else if u { 2 } else { 3 };
            if size >= container || opcode == 1 && u {
                return None;
            }
            let flip = (1 << (container - size)) - 1;
            cpu.v[rd] = build(size, full >> size, |i| lane(n, size, i ^ flip));
        }
        2 | 6 => {
            if size == 3 {
                return None;
            }
            cpu.v[rd] = build(size + 1, full >> (size + 1), |i| {
                let sum = number(lane(n, size, i * 2), size, !u) + number(lane(n, size, i * 2 + 1), size, !u);
                (sum as u64).wrapping_add(if opcode == 6 { lane(d, size + 1, i) } else { 0 })
            });
        }
        0x12..=0x14 => {
            if size == 3 {
                return None;
            }
            if opcode == 0x13 {
                if scalar || !u {
                    return None;
                }
                let from = if high { n >> 64 } else { n };
                cpu.v[rd] = build(size + 1, 8 >> size, |i| lane(from, size, i) << (8 << size));
                return Some(());
            }
            if scalar && opcode == 0x12 && !u {
                return None;
            }
            let mut r = 0;
            for i in 0..if scalar { 1 } else { 8 >> size } {
                let v = lane(n, size + 1, i);
                let v = match (opcode, u) {
                    (0x12, false) => v,
                    (0x12, true) => saturate(cpu, number(v, size + 1, true), size, false),
                    (_, _) => saturate(cpu, number(v, size + 1, !u), size, !u),
                };
                r = with_lane(r, size, i, v);
            }
            write_narrow(cpu, rd, high, r);
        }
        _ => {
            let bytes = opcode == 5;
            if bytes && (if u { size > 1 } else { size != 0 }) || opcode == 4 && size == 3 {
                return None;
            }
            if scalar && !matches!(opcode, 3 | 7) && size != 3 {
                return None;
            }
            let lane_size = if bytes { 0 } else { size };
            let width = 8u32 << size;
            let count = lanes(w, lane_size, scalar)?;
            let mut r = 0;
            for i in 0..count {
                let a = lane(n, lane_size, i);
                let x = number(a, lane_size, true);
                let v = match (opcode, u) {
                    (3, _) => {
                        let sum = number(lane(d, size, i), size, !u) + number(a, size, u);
                        saturate(cpu, sum, size, !u)
                    }
                    (4, true) => (a.leading_zeros() + width - 64) as u64,
                    (4, false) => {
                        let sign_flips = (x ^ (x >> 1)) as u64 & mask(size);
                        (sign_flips.leading_zeros() + width - 64 - 1).min(width - 1) as u64
                    }
                    (5, false) => a.count_ones() as u64,
                    (5, true) if size == 0 => !a,
                    (5, true) => (a as u8).reverse_bits() as u64,
                    (7, false) => saturate(cpu, x.abs(), size, true),
                    (7, true) => saturate(cpu, -x, size, true),
                    (8, false) => all_ones(size, x > 0),
                    (8, true) => all_ones(size, x >= 0),
                    (9, false) => all_ones(size, x == 0),
                    (9, true) => all_ones(size, x <= 0),
                    (0xa, false) => all_ones(size, x < 0),
                    (0xb, false) => x.abs() as u64,
                    (0xb, true) => -x as u64,
                    _ => return None,
                };
                r = with_lane(r, lane_size, i, v);
            }
            cpu.v[rd] = r;
        }
    }
    Some(())
}

fn two_registers_float(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, u, a, opcode) = (reg(w, 0), bit(w, 29), bit(w, 23), bits(w, 12, 5));
    let n = cpu.v[reg(w, 5)];
    let fpcr = cpu.fpcr;
    let high = bit(w, 30) && !scalar;
    let double_lanes = bit(w, 22);
    match (opcode, a) {
        (0x16, false) => {
            // FCVTN, and FCVTXN, which rounds to odd.
            let r = match (u, double_lanes) {
                (false, true) if !scalar => build(2, 2, |i| real::narrow(lane(n, 3, i), fpcr) as u64),
                (false, false) if !scalar => {
                    build(1, 4, |i| real::double_to_half(real::widen(lane(n, 2, i) as u32, fpcr), fpcr) as u64)
                }
                (true, true) => build(2, if scalar { 1 } else { 2 }, |i| single::flush(narrow_to_odd(lane(n, 3, i), fpcr), fpcr) as u64),
                _ => return None,
            };
            write_narrow(cpu, rd, high, r);
            return Some(());
        }
        (0x17, false) if !scalar && !u => {
            let from = if high { n >> 64 } else { n };
            cpu.v[rd] = if double_lanes {
                build(3, 2, |i| real::widen(lane(from, 2, i) as u32, fpcr))
            } else {
                build(2, 4, |i| real::narrow(real::half_to_double(lane(from, 1, i) as u16, fpcr), fpcr) as u64)
            };
            return Some(());
        }
        _ => {}
    }
    let size = 2 + double_lanes as u32;
    let count = lanes(w, size, scalar)?;
    let rounding = matches!(opcode, 0x18 | 0x19) || opcode == 0xf || opcode == 0x1f && !(scalar && !u);
    if scalar && rounding {
        return None;
    }
    let mut r = 0;
    for i in 0..count {
        let x = lane(n, size, i);
        let round = |mode| float_round(size, x, mode, fpcr);
        let convert = |mode| to_int(size, x, mode, 0, !u, size == 3, fpcr);
        let compare = |f: fn(Ordering) -> bool| all_ones(size, float_compare(size, x, 0, fpcr).is_some_and(f));
        let v = match (opcode, a, u) {
            (0xc, true, false) => compare(Ordering::is_gt),
            (0xc, true, true) => compare(Ordering::is_ge),
            (0xd, true, false) => compare(Ordering::is_eq),
            (0xd, true, true) => compare(Ordering::is_le),
            (0xe, true, false) => compare(Ordering::is_lt),
            (0xf, true, false) => float_abs(size, x),
            (0xf, true, true) => float_negate(size, x),
            (0x18, false, false) => round(Round::Even),
            (0x18, false, true) => round(Round::Away),
            (0x18, true, false) => round(Round::Up),
            (0x19, false, false) => round(Round::Down),
            (0x19, true, false) => round(Round::Zero),
            (0x19, _, true) => round(Round::current(fpcr)),
            (0x1a, false, _) => convert(Round::Even),
            (0x1a, true, _) => convert(Round::Up),
            (0x1b, false, _) => convert(Round::Down),
            (0x1b, true, _) => convert(Round::Zero),
            (0x1c, false, _) => convert(Round::Away),
            (0x1c, true, _) if size == 2 && !scalar => int_estimate(x as u32, u) as u64,
            (0x1d, false, _) => from_int(size, number(x, size, !u) as u64, 0, !u),
            (0x1d, true, false) if size == 3 => double::recip_estimate(x, fpcr),
            (0x1d, true, false) => single::recip_estimate(x as u32, fpcr) as u64,
            (0x1d, true, true) if size == 3 => double::sqrt_estimate(x, fpcr),
            (0x1d, true, true) => single::sqrt_estimate(x as u32, fpcr) as u64,
            (0x1f, true, true) => float_sqrt(size, x, fpcr),
            (0x1f, true, false) if size == 3 => double::recip_exponent(x, fpcr),
            (0x1f, true, false) => single::recip_exponent(x as u32, fpcr) as u64,
            _ => return None,
        };
        r = with_lane(r, size, i, v);
    }
    cpu.v[rd] = r;
    Some(())
}

/// Narrows by cutting off, with the last bit telling whether anything was lost.
fn narrow_to_odd(v: u64, fpcr: u32) -> u32 {
    let v = double::flush(v, fpcr);
    let x = f64::from_bits(v);
    let r = real::narrow(v, fpcr);
    let back = f32::from_bits(r) as f64;
    if x.is_nan() || back == x {
        return r;
    }
    let cut = if back.abs() > x.abs() { r - 1 } else { r };
    cut | 1
}

/// URECPE and URSQRTE.
fn int_estimate(v: u32, sqrt: bool) -> u32 {
    if sqrt {
        if v >> 30 == 0 { u32::MAX } else { real::sqrt_table(v >> 23) << 23 }
    } else if v >> 31 == 0 {
        u32::MAX
    } else {
        real::recip_table(v >> 23) << 23
    }
}

fn scalar_pairwise(cpu: &mut Cpu, w: u32) -> Option<()> {
    let n = cpu.v[reg(w, 5)];
    let (u, a, opcode) = (bit(w, 29), bit(w, 23), bits(w, 12, 5));
    cpu.v[reg(w, 0)] = if (u, opcode, bits(w, 22, 2)) == (false, 0x1b, 3) {
        lane(n, 3, 0).wrapping_add(lane(n, 3, 1)) as u128
    } else {
        let op = match (u, opcode, a) {
            (true, 0xc, false) => Op::MaxNum,
            (true, 0xc, true) => Op::MinNum,
            (true, 0xd, false) => Op::Add,
            (true, 0xf, false) => Op::Max,
            (true, 0xf, true) => Op::Min,
            _ => return None,
        };
        let size = 2 + bits(w, 22, 1);
        float_binary(op, size, lane(n, size, 0), lane(n, size, 1), cpu.fpcr) as u128
    };
    Some(())
}

fn across(cpu: &mut Cpu, w: u32) -> Option<()> {
    let n = cpu.v[reg(w, 5)];
    let (u, opcode, size) = (bit(w, 29), bits(w, 12, 5), bits(w, 22, 2));
    let r = if matches!(opcode, 0xc | 0xf) {
        if !u || size & 1 != 0 || !bit(w, 30) {
            return None;
        }
        let op = match (opcode, size) {
            (0xc, 0) => Op::MaxNum,
            (0xc, _) => Op::MinNum,
            (_, 0) => Op::Max,
            _ => Op::Min,
        };
        let pair = |i| float_binary(op, 2, lane(n, 2, i), lane(n, 2, i + 1), cpu.fpcr);
        float_binary(op, 2, pair(0), pair(2), cpu.fpcr)
    } else {
        if size == 3 || size == 2 && !bit(w, 30) {
            return None;
        }
        let values = (0..lanes(w, size, false)?).map(|i| number(lane(n, size, i), size, !u));
        match opcode {
            3 => values.sum::<i128>() as u64 & mask(size + 1),
            0xa => values.max()? as u64 & mask(size),
            0x1a => values.min()? as u64 & mask(size),
            0x1b if !u => values.sum::<i128>() as u64 & mask(size),
            _ => return None,
        }
    };
    cpu.v[reg(w, 0)] = r as u128;
    Some(())
}

/// DUP, INS, SMOV and UMOV.
fn copy(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, rn, imm5, imm4) = (reg(w, 0), reg(w, 5), bits(w, 16, 5), bits(w, 11, 4));
    let q = bit(w, 30);
    let size = imm5.trailing_zeros();
    if size > 3 {
        return None;
    }
    let index = imm5 >> (size + 1);
    if scalar {
        if bit(w, 29) || imm4 != 0 {
            return None;
        }
        cpu.v[rd] = lane(cpu.v[rn], size, index) as u128;
        return Some(());
    }
    if bit(w, 29) {
        cpu.v[rd] = with_lane(cpu.v[rd], size, index, lane(cpu.v[rn], size, imm4 >> size));
        return q.then_some(());
    }
    let general = cpu.r(rn as u8);
    match imm4 {
        0 | 1 => {
            let v = if imm4 == 0 { lane(cpu.v[rn], size, index) } else { general };
            cpu.v[rd] = build(size, lanes(w, size, false)?, |_| v);
        }
        3 if q => cpu.v[rd] = with_lane(cpu.v[rd], size, index, general),
        5 if size < 2 + q as u32 => {
            let v = number(lane(cpu.v[rn], size, index), size, true) as u64;
            cpu.set(rd as u8, if q { v } else { v as u32 as u64 });
        }
        7 if q == (size == 3) => cpu.set(rd as u8, lane(cpu.v[rn], size, index)),
        _ => return None,
    }
    Some(())
}

fn extract(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (n, m, at) = (cpu.v[reg(w, 5)], cpu.v[reg(w, 16)], bits(w, 11, 4));
    if bit(w, 10) || bits(w, 22, 2) != 0 {
        return None;
    }
    cpu.v[reg(w, 0)] = if bit(w, 30) {
        if at == 0 { n } else { n >> (at * 8) | m << (128 - at * 8) }
    } else if at < 8 {
        (n as u64 as u128 | m << 64) >> (at * 8) & u64::MAX as u128
    } else {
        return None;
    };
    Some(())
}

fn table(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (rd, rn, m) = (reg(w, 0), reg(w, 5), cpu.v[reg(w, 16)]);
    let (registers, keep) = (bits(w, 13, 2) + 1, bit(w, 12));
    if bits(w, 22, 2) != 0 {
        return None;
    }
    cpu.v[rd] = build(0, lanes(w, 0, false)?, |i| {
        let index = lane(m, 0, i) as u32;
        if index < registers * 16 {
            lane(cpu.v[(rn + index as usize / 16) % 32], 0, index % 16)
        } else if keep {
            lane(cpu.v[rd], 0, i)
        } else {
            0
        }
    });
    Some(())
}

/// UZP, TRN and ZIP.
fn permute(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (n, m, size) = (cpu.v[reg(w, 5)], cpu.v[reg(w, 16)], bits(w, 22, 2));
    let count = lanes(w, size, false)?;
    let second = bits(w, 14, 1);
    let opcode = bits(w, 12, 2);
    if bits(w, 10, 2) != 2 || opcode == 0 {
        return None;
    }
    cpu.v[reg(w, 0)] = build(size, count, |i| match opcode {
        1 => {
            let at = i * 2 + second;
            if at < count { lane(n, size, at) } else { lane(m, size, at - count) }
        }
        2 => lane(if i & 1 == 0 { n } else { m }, size, (i & !1) + second),
        _ => lane(if i & 1 == 0 { n } else { m }, size, i / 2 + second * count / 2),
    });
    Some(())
}

/// MOVI, MVNI, ORR, BIC and FMOV with an immediate.
fn modified_immediate(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (rd, op, cmode) = (reg(w, 0), bit(w, 29), bits(w, 12, 4));
    let imm = (bits(w, 16, 3) << 5 | bits(w, 5, 5)) as u64;
    if bit(w, 11) {
        return None;
    }
    let repeat32 = |v: u64| v | v << 32;
    let repeat16 = |v: u64| repeat32(v | v << 16);
    let value = match cmode {
        0..=7 => repeat32(imm << (cmode / 2 * 8)),
        8..=11 => repeat16(imm << ((cmode - 8) / 2 * 8)),
        12 => repeat32(imm << 8 | 0xff),
        13 => repeat32(imm << 16 | 0xffff),
        14 if !op => imm * 0x0101_0101_0101_0101,
        14 => (0..8).filter(|i| imm >> i & 1 != 0).fold(0, |v, i| v | 0xff << (i * 8)),
        _ if !op => repeat32(float_imm(2, imm as u32)),
        _ if bit(w, 30) => float_imm(3, imm as u32),
        _ => return None,
    };
    let value = value as u128 | (value as u128) << 64;
    let old = cpu.v[rd];
    let r = match (cmode, op) {
        (12 | 13, true) => !value,
        (12.., _) => value,
        (c, false) if c & 1 != 0 => old | value,
        (c, true) if c & 1 != 0 => old & !value,
        (_, false) => value,
        (_, true) => !value,
    };
    cpu.v[rd] = if bit(w, 30) { r } else { r as u64 as u128 };
    Some(())
}

fn shift_immediate(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, u, opcode) = (reg(w, 0), bit(w, 29), bits(w, 11, 5));
    let (n, d) = (cpu.v[reg(w, 5)], cpu.v[rd]);
    let immediate = bits(w, 16, 7);
    let size = (immediate >> 3).ilog2();
    let width = 8i32 << size;
    let (left, right) = (immediate as i32 - width, 2 * width - immediate as i32);
    let high = bit(w, 30) && !scalar;
    match opcode {
        0x10..=0x13 => {
            // Narrowing.
            let saturating = u || opcode >= 0x12;
            if size == 3 || scalar && !saturating {
                return None;
            }
            let (from_signed, to_signed) = if opcode < 0x12 { (u, false) } else { (!u, !u) };
            let mut r = 0;
            for i in 0..if scalar { 1 } else { 8 >> size } {
                let v = shift_number(number(lane(n, size + 1, i), size + 1, from_signed), -right, opcode & 1 != 0);
                let v = if saturating { saturate(cpu, v, size, to_signed) } else { v as u64 };
                r = with_lane(r, size, i, v);
            }
            write_narrow(cpu, rd, high, r);
            return Some(());
        }
        0x14 => {
            if size == 3 || scalar {
                return None;
            }
            let from = if high { n >> 64 } else { n };
            cpu.v[rd] = build(size + 1, 8 >> size, |i| (number(lane(from, size, i), size, !u) << left) as u64);
            return Some(());
        }
        _ => {}
    }
    let count = lanes(w, size, scalar)?;
    if scalar && size != 3 && !matches!(opcode, 0xc | 0xe | 0x1c | 0x1f) || opcode >= 0x1c && size < 2 {
        return None;
    }
    let fpcr = cpu.fpcr;
    let mut r = 0;
    for i in 0..count {
        let (a, old) = (lane(n, size, i), lane(d, size, i));
        let x = number(a, size, !u);
        let v = match (opcode, u) {
            (0, _) => shift_number(x, -right, false) as u64,
            (2, _) => old.wrapping_add(shift_number(x, -right, false) as u64),
            (4, _) => shift_number(x, -right, true) as u64,
            (6, _) => old.wrapping_add(shift_number(x, -right, true) as u64),
            (8, true) => {
                let kept = if right == width { mask(size) } else { !(mask(size) >> right) };
                old & kept | (a as u128 >> right) as u64
            }
            (0xa, false) => a << left,
            (0xa, true) => old & ((1u64 << left) - 1) | a << left,
            (0xc, true) => saturate(cpu, number(a, size, true) << left, size, false),
            (0xe, _) => saturate(cpu, x << left, size, !u),
            (0x1c, _) => from_int(size, x as u64, right as u32, !u),
            (0x1f, _) => to_int(size, a, Round::Zero, right as u32, !u, size == 3, fpcr),
            _ => return None,
        };
        r = with_lane(r, size, i, v);
    }
    cpu.v[rd] = r;
    Some(())
}

fn by_element(cpu: &mut Cpu, w: u32, scalar: bool) -> Option<()> {
    let (rd, u, opcode, size) = (reg(w, 0), bit(w, 29), bits(w, 12, 4), bits(w, 22, 2));
    let (n, d) = (cpu.v[reg(w, 5)], cpu.v[rd]);
    let (h, l, m) = (bits(w, 11, 1), bits(w, 21, 1), bits(w, 20, 1));
    let fpcr = cpu.fpcr;
    if matches!(opcode, 1 | 5 | 9) {
        if size < 2 || u && opcode != 9 || size == 3 && l != 0 {
            return None;
        }
        let index = if size == 3 { h } else { h << 1 | l };
        let y = lane(cpu.v[reg(w, 16)], size, index);
        cpu.v[rd] = build(size, lanes(w, size, scalar)?, |i| {
            let x = lane(n, size, i);
            match opcode {
                1 => float_mul_add(size, lane(d, size, i), x, y, fpcr),
                5 => float_mul_add(size, lane(d, size, i), float_negate(size, x), y, fpcr),
                _ => float_binary(if u { Op::MulX } else { Op::Mul }, size, x, y, fpcr),
            }
        });
        return Some(());
    }
    let element = match size {
        1 => lane(cpu.v[bits(w, 16, 4) as usize], 1, h << 2 | l << 1 | m),
        2 => lane(cpu.v[reg(w, 16)], 2, h << 1 | l),
        _ => return None,
    };
    let doubling = matches!(opcode, 3 | 7 | 0xb..=0xd);
    if scalar && !doubling || doubling && u {
        return None;
    }
    if matches!(opcode, 0 | 4 | 8 | 0xc | 0xd) {
        let mut r = 0;
        for i in 0..lanes(w, size, scalar)? {
            let (a, old) = (lane(n, size, i), lane(d, size, i));
            let product = a.wrapping_mul(element);
            let v = match (opcode, u) {
                (0, true) => old.wrapping_add(product),
                (4, true) => old.wrapping_sub(product),
                (8, false) => product,
                (0xc | 0xd, _) => doubling_high(cpu, a, element, size, opcode == 0xd),
                _ => return None,
            };
            r = with_lane(r, size, i, v);
        }
        cpu.v[rd] = r;
        return Some(());
    }
    let from = if bit(w, 30) && !scalar { n >> 64 } else { n };
    let y = number(element, size, !u);
    let mut r = 0;
    for i in 0..if scalar { 1 } else { 8 >> size } {
        let product = number(lane(from, size, i), size, !u) * y;
        let acc = lane(d, size + 1, i);
        let v = match opcode {
            2 => acc as i128 + product,
            6 => acc as i128 - product,
            0xa => product,
            _ => {
                let same = match opcode {
                    3 => 9,
                    7 => 0xb,
                    0xb => 0xd,
                    _ => return None,
                };
                let doubled = saturate(cpu, product * 2, size + 1, true);
                doubling_accumulate(cpu, same, acc, doubled, size + 1)?
            }
        };
        r = with_lane(r, size + 1, i, v as u64);
    }
    cpu.v[rd] = r;
    Some(())
}

// LD1 to LD4 and ST1 to ST4.

fn structures(cpu: &mut Cpu, mem: &Memory, w: u32) -> Result<Option<()>, Stop> {
    let (rt, rn, rm) = (reg(w, 0), reg(w, 5), reg(w, 16));
    let (q, single_lane, post, load) = (bit(w, 30), bit(w, 24), bit(w, 23), bit(w, 22));
    if bit(w, 31) || !post && rm != 0 {
        return Ok(None);
    }
    // (register, lane) in memory order. `None` for every lane, which only the replicating loads use.
    let mut order: Vec<(usize, Option<u32>)> = Vec::new();
    let size;
    if single_lane {
        let (opcode, s) = (bits(w, 13, 3), bits(w, 12, 1));
        let count = ((opcode & 1) << 1 | bits(w, 21, 1)) + 1;
        let position = (q as u32) << 3 | s << 2 | bits(w, 10, 2);
        let index = match opcode >> 1 {
            0 => (0, Some(position)),
            1 if position & 1 == 0 => (1, Some(position >> 1)),
            2 if position & 3 == 0 => (2, Some(position >> 2)),
            2 if position & 7 == 1 => (3, Some(position >> 3)),
            3 if load && s == 0 => (bits(w, 10, 2), None),
            _ => return Ok(None),
        };
        size = index.0;
        order.extend((0..count).map(|i| ((rt + i as usize) % 32, index.1)));
    } else {
        size = bits(w, 10, 2);
        let (registers, interleaved) = match bits(w, 12, 4) {
            0 => (4, true),
            2 => (4, false),
            4 => (3, true),
            6 => (3, false),
            7 => (1, false),
            8 => (2, true),
            10 => (2, false),
            _ => return Ok(None),
        };
        if bit(w, 21) || interleaved && size == 3 && !q {
            return Ok(None);
        }
        let count = (8 << q as u32) >> size;
        for outer in 0..if interleaved { count } else { registers } {
            for inner in 0..if interleaved { registers } else { count } {
                let (register, lane) = if interleaved { (inner, outer) } else { (outer, inner) };
                order.push(((rt + register as usize) % 32, Some(lane)));
            }
        }
    }
    let base = cpu.x[rn];
    let bytes = order.len() << size;
    let mut data = [0; 64];
    if load {
        mem.read_bytes(base, &mut data[..bytes])?;
        if !single_lane {
            for &(register, _) in &order {
                cpu.v[register] = 0;
            }
        }
    }
    for (i, &(register, index)) in order.iter().enumerate() {
        let at = i << size..(i + 1) << size;
        if load {
            let mut value = [0; 8];
            value[..1 << size].copy_from_slice(&data[at]);
            let value = u64::from_le_bytes(value);
            cpu.v[register] = match index {
                Some(index) => with_lane(cpu.v[register], size, index, value),
                None => build(size, (8 << q as u32) >> size, |_| value),
            };
        } else {
            let value = lane(cpu.v[register], size, index.unwrap_or(0));
            data[at].copy_from_slice(&value.to_le_bytes()[..1 << size]);
        }
    }
    if !load {
        mem.write_bytes(base, &data[..bytes])?;
    }
    if post {
        cpu.x[rn] = base.wrapping_add(if rm == 31 { bytes as u64 } else { cpu.x[rm] });
    }
    Ok(Some(()))
}
