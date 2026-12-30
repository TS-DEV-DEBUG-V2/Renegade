// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/convert.rs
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

//! Fast paths for the less usual conversions between kinds of numbers, and for rounding.
//!
//! As in `vector`, whatever the host does differently is noticed before anything is written.

use super::asm::{cc, Jump, RAX, RBX};
use super::emit::{v, Block, HostFlags};
use super::vector::{bit, bits, packed, reg, scalar, AWAY, DOWN, NEAREST, NONE, P66, PF3, TRUNCATE, UP};

impl Block {
    /// Emits a conversion. `false` if there is no fast path.
    pub(super) fn convert(&mut self, w: u32, pc: u64) -> bool {
        let before = self.flags;
        self.flags = HostFlags::Unknown;
        let done = if w & 0x7f20_0000 == 0x1e00_0000 {
            self.fixed_point(w, pc)
        } else if w & 0x7f36_fc00 == 0x1e24_0000 && !bit(w, 23) && bits(w, 19, 2) == 0 {
            // FCVTAS and FCVTAU
            self.to_int(w, pc, bit(w, 22), !bit(w, 16), AWAY, false)
        } else if w & 0xffbf_fc00 == 0x7e21_d800 {
            // UCVTF from a vector register
            let double = bit(w, 22);
            self.a.rm(double, &[0x8b], RAX, RBX, v(reg(w, 5)));
            self.from_int(w, pc, double, double, false)
        } else if w & 0xdf80_0400 == 0x5f00_0400 {
            self.fixed_lane(w, pc)
        } else if w & 0x9f80_fc00 == 0x0f00_e400 {
            self.fixed_lanes(w)
        } else if w & 0xffe0_fc00 == 0x5e00_0400 {
            self.first_of(w)
        } else if w & 0x9f3e_0c00 == 0x0e20_0800 {
            self.real_lanes(w, pc)
        } else {
            false
        };
        if !done {
            self.flags = before;
        }
        done
    }

    /// 2 to the power of `exponent` in all lanes. Uses RAX.
    fn power(&mut self, xmm: u8, double: bool, exponent: i32) {
        let bits = if double { ((1023 + exponent) as u64) << 52 } else { ((127 + exponent) as u64) << 23 };
        self.splat(xmm, 2 + double as u32, bits);
    }

    /// Multiplies the scalar in XMM0 by a power of two. Uses XMM1 and RAX.
    pub(super) fn scale(&mut self, double: bool, exponent: i32) {
        self.power(1, double, exponent);
        self.a.sse(scalar(double), false, &[0x0f, 0x59], 0, 1);
    }

    /// Adds almost a half, away from zero, so that cutting off the fraction rounds to the nearest number.
    /// `prefix` says for which lanes.
    pub(super) fn add_half(&mut self, double: bool, prefix: u8) {
        let size = 2 + double as u32;
        self.splat(1, size, if double { 1 << 63 } else { 1 << 31 });
        self.a.sse(NONE, false, &[0x0f, 0x54], 1, 0);
        // The last number below a half. A half itself would round up what is just below it.
        self.splat(2, size, if double { 0x3fdf_ffff_ffff_ffff } else { 0x3eff_ffff });
        self.a.sse(NONE, false, &[0x0f, 0x56], 1, 2);
        self.a.sse(prefix, false, &[0x0f, 0x58], 0, 1);
    }

    /// Between general registers and numbers with a fraction.
    fn fixed_point(&mut self, w: u32, pc: u64) -> bool {
        let (wide, double, scale) = (bit(w, 31), bit(w, 22), bits(w, 10, 6));
        if bit(w, 23) || !wide && scale < 32 {
            return false;
        }
        let fraction = 64 - scale as i32;
        match bits(w, 16, 5) {
            op @ (0b11000 | 0b11001) => self.to_int_scaled(w, pc, double, op & 1 == 0, TRUNCATE, false, fraction),
            op @ (0b00010 | 0b00011) => {
                self.get(RAX, reg(w, 5), false);
                self.from_int_scaled(w, pc, double, wide, op & 1 == 0, -fraction)
            }
            _ => false,
        }
    }

    /// The same inside vector registers, for one lane.
    fn fixed_lane(&mut self, w: u32, pc: u64) -> bool {
        let (immediate, signed) = (bits(w, 16, 7), !bit(w, 29));
        let double = match immediate {
            32..=63 => false,
            64.. => true,
            _ => return false,
        };
        let fraction = (if double { 128 } else { 64 }) - immediate as i32;
        match bits(w, 11, 5) {
            0b11100 => {
                self.a.rm(double, &[0x8b], RAX, RBX, v(reg(w, 5)));
                self.from_int_scaled(w, pc, double, double, signed, -fraction)
            }
            0b11111 => self.to_int_scaled(w, pc, double, signed, TRUNCATE, true, fraction),
            _ => false,
        }
    }

    /// SCVTF and UCVTF with a fraction, for four lanes.
    fn fixed_lanes(&mut self, w: u32) -> bool {
        let (immediate, full) = (bits(w, 16, 7), bit(w, 30));
        if !(32..64).contains(&immediate) {
            return false;
        }
        self.load_vec(0, reg(w, 5), full);
        self.lanes_from_ints(!bit(w, 29));
        self.power(1, false, immediate as i32 - 64);
        self.a.sse(NONE, false, &[0x0f, 0x59], 0, 1);
        self.store_vec(reg(w, 0), full);
        true
    }

    /// Converts the four integers in XMM0. Uses XMM1 and XMM2.
    fn lanes_from_ints(&mut self, signed: bool) {
        if signed {
            self.a.sse(NONE, false, &[0x0f, 0x5b], 0, 0);
            return;
        }
        // Both halves are exact, so only the sum is rounded.
        self.a.sse(P66, false, &[0x0f, 0x6f], 1, 0);
        for (digit, xmm) in [(6, 0), (2, 0), (2, 1)] {
            self.a.sse(P66, false, &[0x0f, 0x72], digit, xmm);
            self.a.byte(16);
        }
        self.a.sse(NONE, false, &[0x0f, 0x5b], 0, 0);
        self.a.sse(NONE, false, &[0x0f, 0x5b], 1, 1);
        self.power(2, false, 16);
        self.a.sse(NONE, false, &[0x0f, 0x59], 1, 2);
        self.a.sse(NONE, false, &[0x0f, 0x58], 0, 1);
    }

    /// DUP of one lane to a scalar.
    fn first_of(&mut self, w: u32) -> bool {
        let lane = bits(w, 16, 5);
        let size = lane.trailing_zeros();
        if size > 3 {
            return false;
        }
        let load: &[u8] = [&[0x0f, 0xb6][..], &[0x0f, 0xb7], &[0x8b], &[0x8b]][size as usize];
        self.a.rm(size == 3, load, RAX, RBX, v(reg(w, 5)) + (lane >> (size + 1) << size) as i32);
        self.store_scalar_int(reg(w, 0));
        true
    }

    /// Instructions with one source that work on all lanes.
    fn real_lanes(&mut self, w: u32, pc: u64) -> bool {
        let (rd, rn, full, u) = (reg(w, 0), reg(w, 5), bit(w, 30), bit(w, 29));
        let (double, high, op) = (bit(w, 22), bit(w, 23), bits(w, 12, 5));
        let jumps: Vec<Jump> = Vec::new();
        match (op, u, high) {
            // FCVTN, and its second form that keeps the lower half
            (0x16, false, false) if double => {
                self.load_vec(0, rn, true);
                self.a.sse(P66, false, &[0x0f, 0x5a], 0, 0);
                let jumps = vec![self.check_nan(false)];
                if full {
                    self.a.sse_mem(P66, false, &[0x0f, 0xd6], 0, RBX, v(rd) + 8);
                } else {
                    self.store_vec(rd, false);
                }
                self.cold_path(jumps, w, pc);
                true
            }
            // FCVTL
            (0x17, false, false) if double => {
                self.a.sse_mem(PF3, false, &[0x0f, 0x7e], 0, RBX, v(rn) + if full { 8 } else { 0 });
                self.a.sse(NONE, false, &[0x0f, 0x5a], 0, 0);
                let jumps = vec![self.check_nan(true)];
                self.store_vec(rd, true);
                self.cold_path(jumps, w, pc);
                true
            }
            _ if double && !full => false,
            // FABS and FNEG
            (0x0f, _, true) => {
                self.load_vec(0, rn, full);
                let sign = if double { 1 << 63 } else { 1 << 31 };
                let mask = if double { u64::MAX >> 1 } else { (u32::MAX >> 1) as u64 };
                self.splat(1, 2 + double as u32, if u { sign } else { mask });
                self.a.sse(NONE, false, &[0x0f, if u { 0x57 } else { 0x54 }], 0, 1);
                self.store_vec(rd, full);
                true
            }
            // UCVTF
            (0x1d, true, false) if !double => {
                self.load_vec(0, rn, full);
                self.lanes_from_ints(false);
                self.store_vec(rd, full);
                true
            }
            // FRINT
            (0x18 | 0x19, ..) if self.features.sse4 => {
                let mode = match (op, u, high) {
                    (0x18, false, false) | (0x19, true, _) => NEAREST,
                    (0x18, false, true) => UP,
                    (0x18, true, false) => AWAY,
                    (0x19, false, false) => DOWN,
                    (0x19, false, true) => TRUNCATE,
                    _ => return false,
                };
                self.load_vec(0, rn, full);
                if mode == AWAY {
                    self.add_half(double, packed(double));
                }
                self.a.sse(P66, false, &[0x0f, 0x3a, 0x08 | double as u8], 0, 0);
                // Bit 3 keeps the inexact exception quiet.
                self.a.byte(if mode == AWAY { TRUNCATE } else { mode } | 8);
                self.finish_vector(w, pc, double, jumps)
            }
            _ => false,
        }
    }

    /// Converts RAX and multiplies it by a power of two.
    fn from_int_scaled(&mut self, w: u32, pc: u64, double: bool, mut wide: bool, signed: bool, exponent: i32) -> bool {
        let mut jumps = Vec::new();
        if !signed {
            if wide {
                self.a.test(true, RAX, RAX);
                jumps.push(self.a.jump_if(cc::S));
            } else {
                self.a.mov(false, RAX, RAX);
                wide = true;
            }
        }
        self.zero(0);
        self.a.sse(scalar(double), wide, &[0x0f, 0x2a], 0, RAX);
        self.scale(double, exponent);
        self.store_vec(reg(w, 0), true);
        self.cold_path(jumps, w, pc);
        true
    }
}
