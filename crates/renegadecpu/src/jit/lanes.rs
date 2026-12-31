// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/lanes.rs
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

//! Fast paths for whole numbers in vectors: results that are wider or narrower than their operands, saturation, and
//! moving lanes around. These are what decoders of pictures and sound are made of.
//!
//! Sizes of lanes are 0 to 3 for 8 to 64 bits. XMM0 to XMM3 are scratch.

use std::mem::offset_of;

use super::asm::{Alu, RAX, RBX, RCX};
use super::emit::{v, Block, HostFlags};
use super::vector::{bit, bits, reg, NONE, P66, PF2};
use crate::Cpu;

const ADD: [u8; 4] = [0xfc, 0xfd, 0xfe, 0xd4];
const SUB: [u8; 4] = [0xf8, 0xf9, 0xfa, 0xfb];
const AND: &[u8] = &[0x0f, 0xdb];
const OR: &[u8] = &[0x0f, 0xeb];
const XOR: &[u8] = &[0x0f, 0xef];
const MAX_UNSIGNED: [&[u8]; 3] = [&[0x0f, 0xde], &[0x0f, 0x38, 0x3e], &[0x0f, 0x38, 0x3f]];
const MIN_UNSIGNED: [&[u8]; 3] = [&[0x0f, 0xda], &[0x0f, 0x38, 0x3a], &[0x0f, 0x38, 0x3b]];
const MAX_SIGNED: [&[u8]; 3] = [&[0x0f, 0x38, 0x3c], &[0x0f, 0xee], &[0x0f, 0x38, 0x3d]];
const MIN_SIGNED: [&[u8]; 3] = [&[0x0f, 0x38, 0x38], &[0x0f, 0xea], &[0x0f, 0x38, 0x39]];
const EQUAL: [&[u8]; 4] = [&[0x0f, 0x74], &[0x0f, 0x75], &[0x0f, 0x76], &[0x0f, 0x38, 0x29]];
const GREATER: [&[u8]; 4] = [&[0x0f, 0x64], &[0x0f, 0x65], &[0x0f, 0x66], &[0x0f, 0x38, 0x37]];
const SHUFFLE: &[u8] = &[0x0f, 0x38, 0x00];

/// Kinds of shifts by an immediate, as in the instructions.
const RIGHT: u8 = 2;
const RIGHT_SIGNED: u8 = 4;
const LEFT: u8 = 6;

/// A value in every lane of 64 bits.
fn spread(size: u32, value: u64) -> u64 {
    match size {
        0 => (value & 0xff) * 0x0101_0101_0101_0101,
        1 => (value & 0xffff) * 0x0001_0001_0001_0001,
        2 => (value & 0xffff_ffff) * 0x1_0000_0001,
        _ => value,
    }
}

impl Block {
    /// Emits an instruction that `vector` has no fast path for. `false` if there is none here either.
    pub(super) fn lanes(&mut self, w: u32) -> bool {
        if !self.features.sse4 {
            return false;
        }
        if w & 0x9f20_0c00 == 0x0e20_0000 {
            self.different_widths(w)
        } else if w & 0x9f00_0400 == 0x0f00_0000 {
            self.numbers_by_element(w)
        } else if w & 0x9f80_0400 == 0x0f00_0400 && bits(w, 19, 4) != 0 {
            self.more_shifts(w)
        } else if w & 0x9f20_0400 == 0x0e20_0400 {
            self.more_three_same(w)
        } else if w & 0x9f3e_0c00 == 0x0e20_0800 {
            self.more_two_registers(w)
        } else if w & 0xbf20_8c00 == 0x0e00_0800 {
            self.more_permutations(w)
        } else if w & 0xffe0_8400 == 0x2e00_0000 {
            self.extract_half(w)
        } else if w & 0xbfe0_fc00 == 0x0e00_0000 {
            self.look_up(w)
        } else {
            false
        }
    }

    pub(super) fn op(&mut self, code: &[u8], dst: u8, src: u8) {
        self.a.sse(P66, false, code, dst, src);
    }

    pub(super) fn copy_xmm(&mut self, dst: u8, src: u8) {
        self.a.sse(NONE, false, &[0x0f, 0x28], dst, src);
    }

    fn shift(&mut self, size: u32, kind: u8, xmm: u8, amount: u32) {
        self.op(&[0x0f, 0x70 + size as u8], kind, xmm);
        self.a.byte(amount as u8);
    }

    /// Fills a register with lanes of the same value. Uses RAX.
    pub(super) fn splat(&mut self, xmm: u8, size: u32, value: u64) {
        self.a.mov_imm(RAX, spread(size, value));
        self.splat_rax(xmm);
    }

    fn splat_rax(&mut self, xmm: u8) {
        self.a.sse(P66, true, &[0x0f, 0x6e], xmm, RAX);
        self.op(&[0x0f, 0x6c], xmm, xmm);
    }

    /// Loads half of a guest register with every lane twice as wide.
    fn widen(&mut self, xmm: u8, guest: u8, high: bool, size: u32, signed: bool) {
        let at = v(guest) + if high { 8 } else { 0 };
        self.a.sse_mem(P66, false, &widening(size, signed), xmm, RBX, at);
    }

    /// Cuts the lanes of XMM0 to half their width, which `size` is, into its low half.
    fn narrow(&mut self, size: u32) {
        match size {
            2 => {
                self.op(&[0x0f, 0x70], 0, 0);
                self.a.byte(0x08);
            }
            1 => {
                self.shift(2, LEFT, 0, 16);
                self.shift(2, RIGHT_SIGNED, 0, 16);
                self.op(&[0x0f, 0x6b], 0, 0);
            }
            _ => {
                self.shift(1, LEFT, 0, 8);
                self.shift(1, RIGHT, 0, 8);
                self.op(&[0x0f, 0x67], 0, 0);
            }
        }
    }

    /// The same, with the closest number that fits. Whether both sides have signs is given. Uses the others.
    fn narrow_saturated(&mut self, size: u32, from_signed: bool, to_signed: bool) {
        self.copy_xmm(3, 0);
        if !from_signed {
            // The host takes its operand as signed.
            self.splat(1, size + 1, if size == 0 { 0xff } else { 0xffff });
            self.op(MIN_UNSIGNED[size as usize + 1], 0, 1);
        }
        let code: &[u8] = match (size, to_signed) {
            (0, true) => &[0x0f, 0x63],
            (0, false) => &[0x0f, 0x67],
            (_, true) => &[0x0f, 0x6b],
            _ => &[0x0f, 0x38, 0x2b],
        };
        self.op(code, 0, 0);
        self.op(&widening(size, to_signed), 2, 0);
        self.op(EQUAL[size as usize + 1], 2, 3);
        self.note_saturation();
    }

    /// Sets the guest's flag for saturation if any bit in XMM2 is clear. Uses RAX and RCX.
    pub(super) fn note_saturation(&mut self) {
        const SATURATED: i32 = 1 << 27;
        self.op(&[0x0f, 0xd7], RAX, 2);
        // Carry if all of them are set, which leaves zero.
        self.a.alu_imm(false, Alu::Xor, RAX, 0xffff);
        self.a.alu_imm(false, Alu::Cmp, RAX, 1);
        self.a.rr(false, &[0x19], RCX, RCX);
        self.a.rr(false, &[0xf7], 2, RCX);
        self.a.alu_imm(false, Alu::And, RCX, SATURATED);
        self.a.rm(false, &[0x09], RCX, RBX, offset_of!(Cpu, fpsr) as i32);
        self.flags = HostFlags::Unknown;
    }

    /// Writes the low half of XMM0 to one half of a guest register. The low one clears the other.
    fn store_half(&mut self, guest: u8, high: bool) {
        if high {
            self.a.sse_mem(P66, false, &[0x0f, 0xd6], 0, RBX, v(guest) + 8);
        } else {
            self.store_vec(guest, false);
        }
    }

    /// Multiplies XMM0 by XMM1, whose lanes were widened to `size`.
    fn multiply_wide(&mut self, size: u32, signed: bool) {
        let code: &[u8] = match (size, signed) {
            (1, _) => &[0x0f, 0xd5],
            (2, _) => &[0x0f, 0x38, 0x40],
            (_, true) => &[0x0f, 0x38, 0x28],
            _ => &[0x0f, 0xf4],
        };
        self.op(code, 0, 1);
    }

    /// Adds XMM0 to a guest register or subtracts it, and leaves the result in XMM0.
    fn accumulate(&mut self, guest: u8, full: bool, size: u32, subtract: bool) {
        self.copy_xmm(1, 0);
        self.load_vec(0, guest, full);
        self.op(&[0x0f, if subtract { SUB } else { ADD }[size as usize]], 0, 1);
    }

    /// Absolute values of the differences that are in XMM0.
    fn absolute(&mut self, size: u32) {
        self.op(&[0x0f, 0x38, 0x1c + size as u8], 0, 0);
    }

    fn different_widths(&mut self, w: u32) -> bool {
        let (rd, rn, rm, high, signed) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30), !bit(w, 29));
        let (size, op) = (bits(w, 22, 2), bits(w, 12, 4));
        if size == 3 {
            return false;
        }
        let wide = size + 1;
        match op {
            0..=3 => {
                if op & 1 == 0 {
                    self.widen(0, rn, high, size, signed);
                } else {
                    self.load_vec(0, rn, true);
                }
                self.widen(1, rm, high, size, signed);
                let code = if op < 2 { ADD } else { SUB }[wide as usize];
                self.op(&[0x0f, code], 0, 1);
            }
            // The upper halves of sums or differences.
            4 | 6 => {
                self.load_vec(0, rn, true);
                self.load_vec(1, rm, true);
                self.op(&[0x0f, if op == 4 { ADD } else { SUB }[wide as usize]], 0, 1);
                let width = 8 << size;
                if !signed {
                    self.splat(1, wide, 1 << (width - 1));
                    self.op(&[0x0f, ADD[wide as usize]], 0, 1);
                }
                self.shift(wide, RIGHT, 0, width);
                self.narrow(size);
                self.store_half(rd, high);
                return true;
            }
            5 | 7 if size < 2 => {
                self.widen(0, rn, high, size, signed);
                self.widen(1, rm, high, size, signed);
                self.op(&[0x0f, SUB[wide as usize]], 0, 1);
                self.absolute(wide);
                if op == 5 {
                    self.accumulate(rd, true, wide, false);
                }
            }
            8 | 10 | 12 => {
                self.widen(0, rn, high, size, signed);
                self.widen(1, rm, high, size, signed);
                self.multiply_wide(wide, signed);
                if op != 12 {
                    self.accumulate(rd, true, wide, op == 10);
                }
            }
            _ => return false,
        }
        self.store_vec(rd, true);
        true
    }

    /// Products with one lane of the second operand.
    fn numbers_by_element(&mut self, w: u32) -> bool {
        let (rd, rn, full, u) = (reg(w, 0), reg(w, 5), bit(w, 30), bit(w, 29));
        let (size, op) = (bits(w, 22, 2), bits(w, 12, 4));
        let (h, l, m) = (bits(w, 11, 1), bits(w, 21, 1), bits(w, 20, 1));
        let (rm, index) = match size {
            1 => (bits(w, 16, 4) as u8, h << 2 | l << 1 | m),
            2 => (reg(w, 16), h << 1 | l),
            _ => return false,
        };
        let is_long = matches!(op, 2 | 6 | 10);
        if !is_long && !matches!((op, u), (8, false) | (0 | 4, true)) {
            return false;
        }
        let at = v(rm) + (index << size) as i32;
        if size == 1 {
            let load: &[u8] = if is_long && !u { &[0x0f, 0xbf] } else { &[0x0f, 0xb7] };
            self.a.rm(false, load, RAX, RBX, at);
            self.op(&[0x0f, 0x6e], 1, RAX);
            if !is_long {
                self.a.sse(PF2, false, &[0x0f, 0x70], 1, 1);
                self.a.byte(0);
            }
        } else {
            self.a.sse_mem(P66, false, &[0x0f, 0x6e], 1, RBX, at);
        }
        self.op(&[0x0f, 0x70], 1, 1);
        self.a.byte(0);
        let result = if is_long { size + 1 } else { size };
        if is_long {
            self.widen(0, rn, full, size, !u);
        } else {
            self.load_vec(0, rn, full);
        }
        self.multiply_wide(result, !u);
        let whole = full || is_long;
        if !matches!(op, 8 | 10) {
            self.accumulate(rd, whole, result, matches!(op, 4 | 6));
        }
        self.store_vec(rd, whole);
        true
    }

    /// Shifts the lanes of XMM0 to the right, also those of 8 bits. Uses XMM1. `false` if the host cannot.
    fn shift_right(&mut self, size: u32, signed: bool, amount: u32) -> bool {
        match (size, signed) {
            (3, true) => return false,
            (0, _) => {
                // Nothing but the sign is left after 7 as well as after 8.
                let amount = if signed { amount.min(7) } else { amount };
                self.shift(1, RIGHT, 0, amount);
                self.splat(1, 0, 0xff >> amount);
                self.op(AND, 0, 1);
                if signed {
                    self.splat(1, 0, 0x80 >> amount);
                    self.op(XOR, 0, 1);
                    self.op(&[0x0f, SUB[0]], 0, 1);
                }
            }
            _ => self.shift(size, if signed { RIGHT_SIGNED } else { RIGHT }, 0, amount),
        }
        true
    }

    /// The same, to the closest number. Uses XMM1 and XMM2.
    fn shift_right_rounded(&mut self, size: u32, signed: bool, amount: u32) -> bool {
        if size == 0 || size == 3 && signed {
            return false;
        }
        // The last bit that is lost.
        let width = 8 << size;
        self.copy_xmm(2, 0);
        self.shift(size, LEFT, 2, width - amount);
        self.shift(size, RIGHT, 2, width - 1);
        self.shift_right(size, signed, amount);
        self.op(&[0x0f, ADD[size as usize]], 0, 2);
        true
    }

    fn more_shifts(&mut self, w: u32) -> bool {
        let (rd, rn, full, u) = (reg(w, 0), reg(w, 5), bit(w, 30), bit(w, 29));
        let (immediate, op) = (bits(w, 16, 7), bits(w, 11, 5));
        let size = (immediate >> 3).ilog2();
        let width = 8 << size;
        if op & 0x1c == 0x10 {
            // To half the width, from whole registers.
            if size == 3 {
                return false;
            }
            let amount = 2 * width - immediate;
            let (rounds, saturates) = (op & 1 != 0, op & 2 != 0 || u);
            // From signed to unsigned numbers for the first two.
            let (from_signed, to_signed) = if op & 2 != 0 { (!u, !u) } else { (u, false) };
            if saturates && size == 2 {
                return false;
            }
            self.load_vec(0, rn, true);
            if rounds {
                if !self.shift_right_rounded(size + 1, from_signed, amount) {
                    return false;
                }
            } else {
                self.shift_right(size + 1, from_signed, amount);
            }
            if saturates {
                self.narrow_saturated(size, from_signed, to_signed);
            } else {
                self.narrow(size);
            }
            self.store_half(rd, full);
            return true;
        }
        if size == 3 && (!full || !u) {
            return false;
        }
        let amount = 2 * width - immediate;
        match op {
            0 | 2 => {
                self.load_vec(0, rn, full);
                self.shift_right(size, !u, amount);
            }
            4 | 6 if size != 0 => {
                self.load_vec(0, rn, full);
                self.shift_right_rounded(size, !u, amount);
            }
            // SHL of bytes.
            0x0a if !u && size == 0 => {
                let left = immediate - width;
                self.load_vec(0, rn, full);
                self.shift(1, LEFT, 0, left);
                self.splat(1, 0, 0xff << left);
                self.op(AND, 0, 1);
            }
            _ => return false,
        }
        if matches!(op, 2 | 6) {
            self.accumulate(rd, full, size, false);
        }
        self.store_vec(rd, full);
        true
    }

    fn more_three_same(&mut self, w: u32) -> bool {
        let (rd, rn, rm, full, u) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30), bit(w, 29));
        let (size, op) = (bits(w, 22, 2), bits(w, 11, 5));
        let s = size as usize;
        if size == 3 && !full {
            return false;
        }
        let is_known = match op {
            // Half of a sum.
            0 => size < 3 && (u || size > 0),
            2 => size < 2 && u,
            1 | 5 => size < 2,
            6 | 7 => u,
            0x0e | 0x0f => size < 3,
            0x11 => !u,
            0x17 => !u && size > 0,
            _ => false,
        };
        if !is_known {
            return false;
        }
        self.load_vec(0, rn, full);
        self.load_vec(1, rm, full);
        match op {
            0 => {
                // What both have, and half of what only one of them has.
                self.copy_xmm(3, 0);
                self.op(AND, 3, 1);
                self.op(XOR, 0, 1);
                self.shift_right(size, !u, 1);
                self.op(&[0x0f, ADD[s]], 0, 3);
            }
            2 => self.op(&[0x0f, [0xe0, 0xe3][s]], 0, 1),
            1 | 5 => {
                self.copy_xmm(2, 0);
                self.op(&[0x0f, if op == 1 { ADD } else { SUB }[s]], 2, 1);
                let first = match (op, u) {
                    (1, true) => 0xdc,
                    (1, false) => 0xec,
                    (_, true) => 0xd8,
                    _ => 0xe8,
                };
                self.op(&[0x0f, first + s as u8], 0, 1);
                // It would be the same if everything did fit.
                self.op(EQUAL[s], 2, 0);
                self.note_saturation();
            }
            6 | 7 if size == 3 => {
                // Signed comparisons work with the signs flipped.
                self.splat(2, 3, 1 << 63);
                self.op(XOR, 0, 2);
                self.op(XOR, 1, 2);
                if op == 6 {
                    self.op(GREATER[3], 0, 1);
                } else {
                    self.op(GREATER[3], 1, 0);
                    self.copy_xmm(0, 1);
                    self.invert();
                }
            }
            6 => {
                // Greater, unless the other one is the largest of both.
                self.op(MAX_UNSIGNED[s], 0, 1);
                self.op(EQUAL[s], 0, 1);
                self.invert();
            }
            7 => {
                self.op(MAX_UNSIGNED[s], 1, 0);
                self.op(EQUAL[s], 0, 1);
            }
            0x0e | 0x0f => {
                let (max, min) = if u { (MAX_UNSIGNED, MIN_UNSIGNED) } else { (MAX_SIGNED, MIN_SIGNED) };
                self.copy_xmm(2, 0);
                self.op(max[s], 0, 1);
                self.op(min[s], 2, 1);
                self.op(&[0x0f, SUB[s]], 0, 2);
                if op == 0x0f {
                    self.accumulate(rd, full, size, false);
                }
            }
            0x11 => {
                self.op(AND, 0, 1);
                self.zero(1);
                self.op(EQUAL[s], 0, 1);
                self.invert();
            }
            _ if size == 3 => {
                self.copy_xmm(2, 0);
                self.op(&[0x0f, 0x6c], 0, 1);
                self.op(&[0x0f, 0x6d], 2, 1);
                self.op(&[0x0f, ADD[3]], 0, 2);
            }
            _ => {
                if !full {
                    self.op(&[0x0f, 0x6c], 0, 1);
                }
                self.op(&[0x0f, 0x38, s as u8], 0, if full { 1 } else { 0 });
            }
        }
        self.store_vec(rd, full);
        true
    }

    fn more_two_registers(&mut self, w: u32) -> bool {
        let (rd, rn, full, u) = (reg(w, 0), reg(w, 5), bit(w, 30), bit(w, 29));
        let (size, op) = (bits(w, 22, 2), bits(w, 12, 5));
        let s = size as usize;
        match (op, u) {
            // To half the width.
            (0x12, true) | (0x14, _) if size < 2 => {
                self.load_vec(0, rn, true);
                let (from_signed, to_signed) = if op == 0x12 { (true, false) } else { (!u, !u) };
                self.narrow_saturated(size, from_signed, to_signed);
                self.store_half(rd, full);
                return true;
            }
            // To twice the width, moved up by the old one.
            (0x13, true) if size < 3 => {
                self.widen(0, rn, full, size, false);
                self.shift(size + 1, LEFT, 0, 8 << size);
                self.store_vec(rd, true);
                return true;
            }
            _ if size == 3 && !full => return false,
            // Comparisons with zero.
            (8 | 9, _) | (0x0a, false) => {
                self.load_vec(0, rn, full);
                self.zero(1);
                match (op, u) {
                    (9, false) => self.op(EQUAL[s], 0, 1),
                    (8, false) | (9, true) => self.op(GREATER[s], 0, 1),
                    _ => {
                        self.op(GREATER[s], 1, 0);
                        self.copy_xmm(0, 1);
                    }
                }
                if u {
                    self.invert();
                }
            }
            (0x0b, false) if size < 3 => {
                self.load_vec(0, rn, full);
                self.absolute(size);
            }
            (0x0b, true) => {
                self.load_vec(1, rn, full);
                self.zero(0);
                self.op(&[0x0f, SUB[s]], 0, 1);
            }
            // Sums of neighbors, maybe added to what is there.
            (2 | 6, _) if size < 2 || size == 2 && u => {
                self.load_vec(0, rn, full);
                self.copy_xmm(1, 0);
                let kind = if u { RIGHT } else { RIGHT_SIGNED };
                self.shift(size + 1, LEFT, 0, 8 << size);
                self.shift(size + 1, kind, 0, 8 << size);
                self.shift(size + 1, kind, 1, 8 << size);
                self.op(&[0x0f, ADD[s + 1]], 0, 1);
                if op == 6 {
                    self.accumulate(rd, full, size + 1, false);
                }
            }
            // Lanes in the opposite order in groups.
            (0 | 1, _) => {
                let group = match (op, u) {
                    (0, false) => 3,
                    (0, true) => 2,
                    (_, false) => 1,
                    _ => return false,
                };
                if size >= group {
                    return false;
                }
                let flip = (1u64 << group) - (1 << size);
                let order = (0..8u64).fold(0, |all, i| all | (i ^ flip) << (i * 8));
                self.a.mov_imm(RAX, order);
                self.a.sse(P66, true, &[0x0f, 0x6e], 1, RAX);
                self.a.mov_imm(RAX, order + 0x0808_0808_0808_0808);
                self.a.sse(P66, true, &[0x0f, 0x6e], 2, RAX);
                self.op(&[0x0f, 0x6c], 1, 2);
                self.load_vec(0, rn, full);
                self.op(SHUFFLE, 0, 1);
            }
            // The number of bits that are set, from a table for each half of a byte.
            (5, false) if size == 0 => {
                self.load_vec(1, rn, full);
                self.copy_xmm(2, 1);
                self.shift(1, RIGHT, 2, 4);
                self.splat(3, 0, 0x0f);
                self.op(AND, 1, 3);
                self.op(AND, 2, 3);
                self.a.mov_imm(RAX, 0x0302_0201_0201_0100);
                self.a.sse(P66, true, &[0x0f, 0x6e], 0, RAX);
                self.a.mov_imm(RAX, 0x0403_0302_0302_0201);
                self.a.sse(P66, true, &[0x0f, 0x6e], 3, RAX);
                self.op(&[0x0f, 0x6c], 0, 3);
                self.copy_xmm(3, 0);
                self.op(SHUFFLE, 0, 1);
                self.op(SHUFFLE, 3, 2);
                self.op(&[0x0f, ADD[0]], 0, 3);
            }
            _ => return false,
        }
        self.store_vec(rd, full);
        true
    }

    fn more_permutations(&mut self, w: u32) -> bool {
        let (rd, rn, rm, full) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30));
        let (size, op) = (bits(w, 22, 2), bits(w, 12, 3));
        let second = op >> 2 != 0;
        if size == 3 {
            return false;
        }
        let width = 8 << size;
        match op & 3 {
            // Every other lane.
            1 if size < 2 => {
                self.load_vec(0, rn, full);
                self.load_vec(1, rm, full);
                if !full {
                    self.op(&[0x0f, 0x6c], 0, 1);
                }
                let registers = if full { &[0u8, 1][..] } else { &[0] };
                for &xmm in registers {
                    if !second {
                        self.shift(size + 1, LEFT, xmm, width);
                    }
                    // With signs for the wider ones, as the host then packs them unchanged.
                    self.shift(size + 1, if size == 0 { RIGHT } else { RIGHT_SIGNED }, xmm, width);
                }
                self.op(&[0x0f, [0x67, 0x6b][size as usize]], 0, if full { 1 } else { 0 });
            }
            // The even or odd lanes of both.
            2 => {
                self.load_vec(0, rn, full);
                self.load_vec(1, rm, full);
                if second {
                    self.shift(size + 1, RIGHT, 0, width);
                    self.shift(size + 1, RIGHT, 1, width);
                    self.shift(size + 1, LEFT, 1, width);
                } else {
                    self.shift(size + 1, LEFT, 0, width);
                    self.shift(size + 1, RIGHT, 0, width);
                    self.shift(size + 1, LEFT, 1, width);
                }
                self.op(OR, 0, 1);
            }
            _ => return false,
        }
        self.store_vec(rd, full);
        true
    }

    /// EXT of half registers.
    fn extract_half(&mut self, w: u32) -> bool {
        if bit(w, 14) {
            return false;
        }
        self.load_vec(0, reg(w, 5), false);
        self.load_vec(1, reg(w, 16), false);
        self.op(&[0x0f, 0x6c], 0, 1);
        self.op(&[0x0f, 0x73], 3, 0);
        self.a.byte(bits(w, 11, 3) as u8);
        self.store_vec(reg(w, 0), false);
        true
    }

    /// TBL with one register. Places outside of it give zero, which the host only does for those from 128 on.
    fn look_up(&mut self, w: u32) -> bool {
        self.load_vec(1, reg(w, 16), true);
        self.splat(2, 0, 0x70);
        self.op(&[0x0f, 0xdc], 1, 2);
        self.load_vec(0, reg(w, 5), true);
        self.op(SHUFFLE, 0, 1);
        self.store_vec(reg(w, 0), bit(w, 30));
        true
    }
}

/// The instruction that makes lanes of a size twice as wide.
fn widening(size: u32, signed: bool) -> [u8; 3] {
    [0x0f, 0x38, [0x20, 0x23, 0x25][size as usize] + if signed { 0 } else { 0x10 }]
}
