// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/real.rs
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


//! Floating point with single numbers.

use super::arm::{bit, bits};
use super::transfer::{copy_lane, double, get_lane, set_lane, single, F0, F1, F2, OUT, STATUS};
use super::translate::{Builder, T0};
use super::words;
use crate::interp::NZCV;

const ADD: u32 = 0x1e20_2800;
const SUB: u32 = 0x1e20_3800;
const MUL: u32 = 0x1e20_0800;
const MUL_NEGATED: u32 = 0x1e20_8800;
const DIV: u32 = 0x1e20_1800;
const MAX_NUMBER: u32 = 0x1e20_6800;
const MIN_NUMBER: u32 = 0x1e20_7800;
const MOVE: u32 = 0x1e20_4000;
const ABS: u32 = 0x1e20_c000;
const NEG: u32 = 0x1e21_4000;
const SQRT: u32 = 0x1e21_c000;
const ROUND_CURRENT: u32 = 0x1e27_c000;
const ROUND_EXACT: u32 = 0x1e27_4000;
const ROUND_ZERO: u32 = 0x1e25_c000;

fn three(op: u32, is_double: bool, rd: u8, rn: u8, rm: u8) -> u32 {
    op | (is_double as u32) << 22 | (rm as u32) << 16 | (rn as u32) << 5 | rd as u32
}

fn two(op: u32, is_double: bool, rd: u8, rn: u8) -> u32 {
    op | (is_double as u32) << 22 | (rn as u32) << 5 | rd as u32
}

/// `ra + rn * rm`, each of the two with its sign turned if asked.
fn fused(is_double: bool, minus_sum: bool, minus_product: bool, rd: u8, rn: u8, rm: u8, ra: u8) -> u32 {
    // ARM64 says whether all is negated, and whether the product is subtracted.
    let op = 0x1f00_0000 | (minus_sum as u32) << 21 | ((minus_sum != minus_product) as u32) << 15;
    three(op, is_double, rd, rn, rm) | (ra as u32) << 10
}

impl Builder {
    pub(super) fn float(&mut self, w: u32) {
        let compared = std::mem::take(&mut self.compared);
        if w >> 28 == 15 {
            return self.new_floats(w);
        }
        match (bits(w, 24, 4), bit(w, 4)) {
            (12 | 13, _) => self.real_memory(w),
            (14, true) => {
                self.compared = compared;
                self.real_transfer(w);
                self.compared = false;
            }
            (14, false) => self.calculate(w),
            _ => self.undefined(),
        }
    }

    /// Numbers of the registers of an instruction: result, first and second operand.
    fn names(w: u32) -> (bool, u8, u8, u8) {
        let is_double = bit(w, 8);
        if is_double {
            (true, double(w, 12, 22), double(w, 16, 7), double(w, 0, 5))
        } else {
            (false, single(w, 12, 22), single(w, 16, 7), single(w, 0, 5))
        }
    }

    fn calculate(&mut self, w: u32) {
        let (is_double, d, n, m) = Self::names(w);
        let op = bits(w, 23, 1) << 2 | bits(w, 20, 2);
        let other = bit(w, 6);
        if op == 7 {
            return if other { self.single_operand(w) } else { self.real_constant(w, is_double, d) };
        }
        let (n, m) = (self.real_in(F0, n, is_double), self.real_in(F1, m, is_double));
        match (op, other) {
            // These round twice, unlike the fused ones.
            (0 | 1, _) => {
                let d = self.real_in(F2, d, is_double);
                // VMLA, VMLS, VNMLS and VNMLA.
                self.w(three(if other { MUL_NEGATED } else { MUL }, is_double, OUT, n, m));
                if op == 0 {
                    self.w(three(ADD, is_double, OUT, d, OUT));
                } else {
                    self.w(three(SUB, is_double, OUT, OUT, d));
                }
            }
            (2, _) => self.w(three(if other { MUL_NEGATED } else { MUL }, is_double, OUT, n, m)),
            (3, _) => self.w(three(if other { SUB } else { ADD }, is_double, OUT, n, m)),
            (4, false) => self.w(three(DIV, is_double, OUT, n, m)),
            (5 | 6, _) => {
                let d = self.real_in(F2, d, is_double);
                self.w(fused(is_double, op == 5, other, OUT, n, m, d));
            }
            _ => return self.undefined(),
        }
        self.real_out(d, OUT, is_double);
    }

    fn real_constant(&mut self, w: u32, is_double: bool, d: u8) {
        let imm = bits(w, 16, 4) << 4 | bits(w, 0, 4);
        self.w(0x1e20_1000 | (is_double as u32) << 22 | imm << 13 | OUT as u32);
        self.real_out(d, OUT, is_double);
    }

    fn single_operand(&mut self, w: u32) {
        let (is_double, d, _, m) = Self::names(w);
        let high = bit(w, 7);
        let what = bits(w, 16, 4);
        let op = match (what, high) {
            (0, false) => MOVE,
            (0, true) => ABS,
            (1, false) => NEG,
            (1, true) => SQRT,
            (6, false) => ROUND_CURRENT,
            (6, true) => ROUND_ZERO,
            (7, false) => ROUND_EXACT,
            (7, true) => {
                let from = self.real_in(F0, m, is_double);
                self.w(if is_double { 0x1e62_4000 } else { 0x1e22_c000 } | (from as u32) << 5 | OUT as u32);
                let to = if is_double { single(w, 12, 22) } else { double(w, 12, 22) };
                return self.real_out(to, OUT, !is_double);
            }
            (2 | 3, _) => return self.half_precision(w, what == 2, high),
            (4 | 5, _) => return self.compare(w, d, m, is_double, what == 5),
            (8, _) => {
                let s = single(w, 0, 5);
                self.w(get_lane(2, false, T0, s / 4, s % 4));
                self.w(two(if high { 0x1e22_0000 } else { 0x1e23_0000 }, is_double, OUT, T0));
                return self.real_out(d, OUT, is_double);
            }
            (12 | 13, _) => {
                let mut from = self.real_in(F0, m, is_double);
                if !high {
                    self.w(two(ROUND_CURRENT, is_double, F1, from));
                    from = F1;
                }
                self.w(two(if what == 13 { 0x1e38_0000 } else { 0x1e39_0000 }, is_double, T0, from));
                let s = single(w, 12, 22);
                return self.w(set_lane(2, s / 4, s % 4, T0));
            }
            (10 | 11 | 14 | 15, _) => return self.fixed_point(w, d, is_double),
            _ => return self.undefined(),
        };
        let from = self.real_in(F0, m, is_double);
        self.w(two(op, is_double, OUT, from));
        self.real_out(d, OUT, is_double);
    }

    fn compare(&mut self, w: u32, d: u8, m: u8, is_double: bool, zero: bool) {
        let d = self.real_in(F0, d, is_double);
        let word = if zero {
            two(0x1e20_2008, is_double, 0, d)
        } else {
            let m = self.real_in(F1, m, is_double);
            three(0x1e20_2000, is_double, 0, d, m)
        };
        let word = word | (bit(w, 7) as u32) << 4;
        self.keeping_flags(|b| {
            b.w(word);
            b.w(words::read_system(STATUS, NZCV));
        });
        // The next instruction mostly wants them as the usual flags, where they are already.
        self.compared = !self.flags_are_live();
    }

    /// VCVTB and VCVTT, between 16 bits and the others.
    fn half_precision(&mut self, w: u32, widen: bool, top: bool) {
        let is_double = bit(w, 8);
        if widen {
            let s = single(w, 0, 5);
            self.w(copy_lane(1, F0, 0, s / 4, (s % 4) * 2 + top as u8));
            self.w(if is_double { 0x1ee2_c000 } else { 0x1ee2_4000 } | (F0 as u32) << 5 | OUT as u32);
            let d = if is_double { double(w, 12, 22) } else { single(w, 12, 22) };
            return self.real_out(d, OUT, is_double);
        }
        let m = if is_double { double(w, 0, 5) } else { single(w, 0, 5) };
        let from = self.real_in(F0, m, is_double);
        self.w(if is_double { 0x1e63_c000 } else { 0x1e23_c000 } | (from as u32) << 5 | OUT as u32);
        let s = single(w, 12, 22);
        self.w(copy_lane(1, s / 4, (s % 4) * 2 + top as u8, OUT, 0));
    }

    /// Between floating point and numbers that count parts. They stay in the same register.
    fn fixed_point(&mut self, w: u32, d: u8, is_double: bool) {
        let (to_fixed, unsigned, is_word) = (bit(w, 18), bit(w, 16), bit(w, 7));
        let size = if is_word { 32u32 } else { 16 };
        let Some(parts) = size.checked_sub(bits(w, 0, 4) << 1 | bits(w, 5, 1)) else { return self.undefined() };
        let (lanes, at) = if is_double { (2, 2) } else { (4, 1) };
        // The number is in the lowest bits of the register.
        let (v, lane) = (d / lanes, d % lanes * at);
        // No parts at all have instructions of their own.
        let (bit21, scale) = if parts == 0 { (1 << 21, 0) } else { (0, (64 - parts) << 10) };
        if to_fixed {
            let from = self.real_in(F0, d, is_double);
            let op = if unsigned { 0x1e19_0000 } else { 0x1e18_0000 };
            self.w(two(op | bit21 | scale, is_double, T0, from));
            if !is_word {
                // Without a sign it can only be too large, and then it looks negative at most once.
                if unsigned {
                    self.keeping_flags(|b| b.limit_unsigned(T0, 0xffff));
                } else {
                    self.keeping_flags(|b| b.limit(T0, true, 16));
                }
            }
            if is_double {
                // The sign goes on to 64 bits.
                if !unsigned {
                    self.w(words::take(true, true, T0, T0, 0, 32));
                }
                self.w(set_lane(3, v, d % lanes, T0));
            } else {
                self.w(set_lane(2, v, lane, T0));
            }
            return;
        }
        self.w(get_lane(2, false, T0, v, lane));
        if !is_word {
            self.w(words::take(false, !unsigned, T0, T0, 0, 16));
        }
        let op = if unsigned { 0x1e03_0000 } else { 0x1e02_0000 };
        self.w(two(op | bit21 | scale, is_double, OUT, T0));
        self.real_out(d, OUT, is_double);
    }

    /// Stops a number without a sign at `top`. Changes the flags.
    fn limit_unsigned(&mut self, reg: u8, top: u32) {
        const LOWER_OR_SAME: u8 = 9;
        self.constant(super::translate::T2, top);
        self.w(words::add(false, true, true, words::ZR, reg, super::translate::T2, crate::decode::Shift::Lsl, 0));
        self.w(words::select(reg, reg, super::translate::T2, LOWER_OR_SAME));
    }

    /// What came with ARMv8, which has no conditions.
    fn new_floats(&mut self, w: u32) {
        let (is_double, d, n, m) = Self::names(w);
        if bits(w, 23, 5) == 0b11100 && !bit(w, 6) && !bit(w, 4) {
            // VSEL, for "equal", "overflow", "greater or equal" and "greater".
            let cond = [0, 6, 10, 12][bits(w, 20, 2) as usize];
            let (n, m) = (self.real_in(F0, n, is_double), self.real_in(F1, m, is_double));
            self.w(three(0x1e20_0c00 | cond << 12, is_double, OUT, n, m));
            return self.real_out(d, OUT, is_double);
        }
        if bits(w, 23, 5) != 0b11101 || bit(w, 4) {
            return self.undefined();
        }
        if bits(w, 20, 2) == 0 {
            let (n, m) = (self.real_in(F0, n, is_double), self.real_in(F1, m, is_double));
            self.w(three(if bit(w, 6) { MIN_NUMBER } else { MAX_NUMBER }, is_double, OUT, n, m));
            return self.real_out(d, OUT, is_double);
        }
        // To the nearest with ties away from zero, to the nearest even one, up, and down.
        let mode = bits(w, 16, 2) as usize;
        match bits(w, 18, 4) {
            0b1110 if bit(w, 6) => {
                let from = self.real_in(F0, m, is_double);
                self.w(two([0x1e26_4000, 0x1e24_4000, 0x1e24_c000, 0x1e25_4000][mode], is_double, OUT, from));
                self.real_out(d, OUT, is_double);
            }
            0b1111 if bit(w, 6) => {
                let from = self.real_in(F0, m, is_double);
                let op = [0x1e24_0000, 0x1e20_0000, 0x1e28_0000, 0x1e30_0000][mode] | (!bit(w, 7) as u32) << 16;
                self.w(two(op, is_double, T0, from));
                let s = single(w, 12, 22);
                self.w(set_lane(2, s / 4, s % 4, T0));
            }
            _ => self.undefined(),
        }
    }
}
