// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/vector.rs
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

//! Fast paths for floating point and vector instructions.
//!
//! Guest vectors stay in `Cpu`, and XMM0 to XMM2 are scratch. The host gives other results than the guest for NaNs,
//! and for numbers that do not fit an integer. Those cases are noticed before anything is written, and go to the
//! interpreter. Blocks only run with the settings in `modes`.

use super::asm::{cc, Alu, Jump, RAX, RBX, RCX};
use super::emit::{v, Block, HostFlags, FLAG_C, FLAG_N, FLAG_V, FLAG_Z};
use crate::float;

pub(super) const P66: u8 = 0x66;
pub(super) const PF2: u8 = 0xf2;
pub(super) const PF3: u8 = 0xf3;
pub(super) const NONE: u8 = 0;

pub(super) const NEAREST: u8 = 0;
pub(super) const DOWN: u8 = 1;
pub(super) const UP: u8 = 2;
pub(super) const TRUNCATE: u8 = 3;
/// To the nearest number, and halves away from zero. The host does not have this.
pub(super) const AWAY: u8 = 4;

/// What the host can do beyond SSE2.
#[derive(Clone, Copy)]
pub struct Features {
    /// Everything up to SSE4.2.
    pub(super) sse4: bool,
    pub(super) fma: bool,
}

impl Features {
    pub fn detect() -> Features {
        Features { sse4: is_x86_feature_detected!("sse4.2"), fma: is_x86_feature_detected!("fma") }
    }

    /// Tells hosts apart that get different code.
    pub fn number(self) -> u64 {
        self.sse4 as u64 | (self.fma as u64) << 1
    }
}

pub(super) fn bits(w: u32, at: u32, len: u32) -> u32 {
    w >> at & ((1 << len) - 1)
}

pub(super) fn bit(w: u32, at: u32) -> bool {
    w >> at & 1 != 0
}

pub(super) fn reg(w: u32, at: u32) -> u8 {
    bits(w, at, 5) as u8
}

/// Prefix of a scalar operation.
pub(super) fn scalar(double: bool) -> u8 {
    if double { PF2 } else { PF3 }
}

/// Prefix of a packed operation, or of a scalar comparison.
pub(super) fn packed(double: bool) -> u8 {
    if double { P66 } else { NONE }
}

impl Block {
    /// Emits a floating point or vector instruction. `false` if there is no fast path.
    pub(super) fn vector(&mut self, w: u32, pc: u64) -> bool {
        let before = self.flags;
        self.flags = HostFlags::Unknown;
        let done = if w & 0x7f00_0000 == 0x1e00_0000 {
            self.scalar_float(w, pc, before)
        } else if w & 0xff00_0000 == 0x1f00_0000 {
            self.scalar_mul_add(w, pc)
        } else if w & 0x9f20_0400 == 0x0e20_0400 {
            self.three_same(w, pc)
        } else if w & 0x9fe0_8400 == 0x0e00_0400 {
            self.flags = before;
            self.copy(w)
        } else if w & 0xbf20_8c00 == 0x0e00_0800 {
            self.flags = before;
            self.permute(w)
        } else if w & 0xffe0_8400 == 0x6e00_0000 {
            self.flags = before;
            self.extract(w)
        } else if w & 0x9ff8_0400 == 0x0f00_0400 {
            self.flags = before;
            float::constant(w).is_some_and(|value| self.vector_constant(reg(w, 0), value))
        } else if w & 0x9f80_0400 == 0x0f00_0400 {
            self.flags = before;
            self.shift_immediate(w)
        } else if w & 0x9f00_0400 == 0x0f00_0000 {
            self.by_element(w, pc)
        } else if w & 0x9f3e_0c00 == 0x0e20_0800 {
            self.two_registers(w, pc)
        } else {
            match w & 0xffff_fc00 {
                0x5e21_d800 => self.convert_scalar_lane(w, false, true),
                0x5e61_d800 => self.convert_scalar_lane(w, true, true),
                0x5ea1_b800 => self.to_int(w, pc, false, true, TRUNCATE, true),
                0x5ee1_b800 => self.to_int(w, pc, true, true, TRUNCATE, true),
                0x7ea1_b800 => self.to_int(w, pc, false, false, TRUNCATE, true),
                0x7ee1_b800 => self.to_int(w, pc, true, false, TRUNCATE, true),
                _ => false,
            }
        };
        if done {
            return true;
        }
        self.flags = before;
        self.lanes(w) || self.more_vectors(w, pc) || self.convert(w, pc) || self.structures(w, pc) || self.interleaved(w, pc) || self.sums(w, pc)
    }

    // Moving values. None of these change the host flags.

    pub(super) fn load_vec(&mut self, xmm: u8, guest: u8, full: bool) {
        if full {
            self.a.sse_mem(NONE, false, &[0x0f, 0x10], xmm, RBX, v(guest));
        } else {
            self.a.sse_mem(PF3, false, &[0x0f, 0x7e], xmm, RBX, v(guest));
        }
    }

    /// Writes XMM0, or only its low half with zeros above.
    pub(super) fn store_vec(&mut self, guest: u8, full: bool) {
        if !full {
            self.a.sse(PF3, false, &[0x0f, 0x7e], 0, 0);
        }
        self.a.sse_mem(NONE, false, &[0x0f, 0x11], 0, RBX, v(guest));
    }

    /// Loads a scalar with zeros above.
    fn load_scalar(&mut self, xmm: u8, guest: u8, double: bool) {
        self.a.sse_mem(scalar(double), false, &[0x0f, 0x10], xmm, RBX, v(guest));
    }

    pub(super) fn zero(&mut self, xmm: u8) {
        self.a.sse(NONE, false, &[0x0f, 0x57], xmm, xmm);
    }

    fn vector_constant(&mut self, guest: u8, value: u128) -> bool {
        self.a.mov_imm(RAX, value as u64);
        self.a.store(RBX, v(guest), RAX);
        if value >> 64 != value & u64::MAX as u128 {
            self.a.mov_imm(RAX, (value >> 64) as u64);
        }
        self.a.store(RBX, v(guest) + 8, RAX);
        true
    }

    /// Writes RAX as a scalar.
    pub(super) fn store_scalar_int(&mut self, guest: u8) {
        self.a.store(RBX, v(guest), RAX);
        self.a.mov_imm(RAX, 0);
        self.a.store(RBX, v(guest) + 8, RAX);
    }

    // Noticing what the host does differently.

    fn check_scalar_nan(&mut self, double: bool) -> Jump {
        self.a.sse(packed(double), false, &[0x0f, 0x2e], 0, 0);
        self.a.jump_if(cc::P)
    }

    /// Jumps if any lane of XMM0 is NaN. Uses XMM2.
    pub(super) fn check_nan(&mut self, double: bool) -> Jump {
        self.a.sse(NONE, false, &[0x0f, 0x28], 2, 0);
        self.a.sse(packed(double), false, &[0x0f, 0xc2], 2, 2);
        self.a.byte(3);
        self.check_lanes()
    }

    /// Jumps if a sign bit in XMM2 is set.
    pub(super) fn check_lanes(&mut self) -> Jump {
        self.a.sse(NONE, false, &[0x0f, 0x50], RAX, 2);
        self.a.test(false, RAX, RAX);
        self.a.jump_if(cc::NE)
    }

    /// Writes a scalar result unless it is NaN.
    fn finish_scalar(&mut self, w: u32, pc: u64, double: bool, mut jumps: Vec<Jump>) -> bool {
        jumps.push(self.check_scalar_nan(double));
        self.store_vec(reg(w, 0), true);
        self.cold_path(jumps, w, pc);
        true
    }

    pub(super) fn finish_vector(&mut self, w: u32, pc: u64, double: bool, mut jumps: Vec<Jump>) -> bool {
        jumps.push(self.check_nan(double));
        self.store_vec(reg(w, 0), bit(w, 30));
        self.cold_path(jumps, w, pc);
        true
    }

    // Scalars.

    fn scalar_float(&mut self, w: u32, pc: u64, before: HostFlags) -> bool {
        let (rd, rn, rm) = (reg(w, 0), reg(w, 5), reg(w, 16));
        if !bit(w, 21) {
            return false;
        }
        if bits(w, 10, 6) == 0 {
            return self.scalar_int(w, pc, before);
        }
        let double = bit(w, 22);
        if bit(w, 31) || bit(w, 23) {
            return false;
        }
        match bits(w, 10, 2) {
            2 => {
                let (op, negate) = match bits(w, 12, 4) {
                    0 => (0x59, false),
                    1 => (0x5e, false),
                    2 => (0x58, false),
                    3 => (0x5c, false),
                    4 | 6 => (0x5f, false),
                    5 | 7 => (0x5d, false),
                    8 => (0x59, true),
                    _ => return false,
                };
                let mut jumps = Vec::new();
                self.load_scalar(0, rn, double);
                if matches!(op, 0x5d | 0x5f) {
                    // Two zeros may have different signs, and then the order matters. This also catches NaNs.
                    self.a.sse_mem(packed(double), false, &[0x0f, 0x2e], 0, RBX, v(rm));
                    jumps.push(self.a.jump_if(cc::E));
                }
                self.a.sse_mem(scalar(double), false, &[0x0f, op], 0, RBX, v(rm));
                if negate {
                    jumps.push(self.check_scalar_nan(double));
                    self.flip_sign(double);
                }
                self.finish_scalar(w, pc, double, jumps)
            }
            3 => {
                self.flags = before;
                let cond = self.condition(bits(w, 12, 4) as u8);
                self.load_scalar(0, rn, double);
                if let Some(cond) = cond {
                    let taken = self.a.jump_if(cond);
                    self.load_scalar(0, rm, double);
                    self.a.land(taken);
                }
                self.store_vec(rd, true);
                true
            }
            1 => false,
            _ if bit(w, 12) => {
                self.flags = before;
                float::constant(w).is_some_and(|value| self.vector_constant(rd, value))
            }
            _ if bit(w, 13) => {
                let mut jumps = Vec::new();
                self.load_scalar(0, rn, double);
                if bit(w, 3) {
                    self.zero(1);
                    self.a.sse(packed(double), false, &[0x0f, 0x2e], 0, 1);
                } else {
                    self.a.sse_mem(packed(double), false, &[0x0f, 0x2e], 0, RBX, v(rm));
                }
                jumps.push(self.a.jump_if(cc::P));
                for (cond, at) in [(cc::B, FLAG_N), (cc::E, FLAG_Z), (cc::AE, FLAG_C)] {
                    self.a.rm(false, &[0x0f, 0x90 | cond], 0, RBX, at);
                }
                self.a.rm(false, &[0xc6], 0, RBX, FLAG_V);
                self.a.byte(0);
                self.cold_path(jumps, w, pc);
                true
            }
            _ if bit(w, 14) => self.scalar_unary(w, pc, before, double),
            _ => false,
        }
    }

    /// Flips the sign of the scalar in XMM0. Uses XMM1 and RAX.
    fn flip_sign(&mut self, double: bool) {
        self.a.mov_imm(RAX, if double { 1 << 63 } else { 1 << 31 });
        self.a.sse(P66, true, &[0x0f, 0x6e], 1, RAX);
        self.a.sse(NONE, false, &[0x0f, 0x57], 0, 1);
    }

    fn scalar_unary(&mut self, w: u32, pc: u64, before: HostFlags, double: bool) -> bool {
        let (rd, rn) = (reg(w, 0), reg(w, 5));
        match bits(w, 15, 6) {
            0 => {
                self.flags = before;
                self.load_scalar(0, rn, double);
                self.store_vec(rd, true);
                true
            }
            op @ (1 | 2) => {
                self.flags = before;
                self.load_scalar(0, rn, double);
                if op == 2 {
                    self.flip_sign(double);
                } else {
                    self.a.mov_imm(RAX, if double { !(1 << 63) } else { !(1u32 << 31) as u64 });
                    self.a.sse(P66, true, &[0x0f, 0x6e], 1, RAX);
                    self.a.sse(NONE, false, &[0x0f, 0x54], 0, 1);
                }
                self.store_vec(rd, true);
                true
            }
            op @ (3 | 4 | 5) => {
                if op != 3 && (op == 5) == double {
                    return false;
                }
                let jumps = Vec::new();
                self.zero(0);
                let code = if op == 3 { 0x51 } else { 0x5a };
                self.a.sse_mem(scalar(double), false, &[0x0f, code], 0, RBX, v(rn));
                self.finish_scalar(w, pc, op == 5 || double && op == 3, jumps)
            }
            op => {
                let mode = match op {
                    8 | 14 | 15 => NEAREST,
                    9 => UP,
                    10 => DOWN,
                    11 => TRUNCATE,
                    12 => AWAY,
                    _ => return false,
                };
                if !self.features.sse4 {
                    return false;
                }
                let jumps = Vec::new();
                self.load_scalar(0, rn, double);
                self.round_scalar(double, mode);
                self.finish_scalar(w, pc, double, jumps)
            }
        }
    }

    fn round_scalar(&mut self, double: bool, mut mode: u8) {
        if mode == AWAY {
            self.add_half(double, scalar(double));
            mode = TRUNCATE;
        }
        self.a.sse(P66, false, &[0x0f, 0x3a, 0x0a | double as u8], 0, 0);
        // Bit 3 keeps the inexact exception quiet.
        self.a.byte(mode | 8);
    }

    fn scalar_int(&mut self, w: u32, pc: u64, before: HostFlags) -> bool {
        let (rd, rn) = (reg(w, 0), reg(w, 5));
        let (wide, kind, mode, op) = (bit(w, 31), bits(w, 22, 2), bits(w, 19, 2), bits(w, 16, 3));
        let double = kind == 1;
        match op {
            6 | 7 => {
                self.flags = before;
                let half = match (wide, kind, mode) {
                    (false, 0, 0) | (true, 1, 0) => 0,
                    (true, 2, 1) => 8,
                    _ => return false,
                };
                if op == 6 {
                    if rd != 31 {
                        let dst = self.host(rd, false);
                        self.a.rm(wide, &[0x8b], dst, RBX, v(rn) + half);
                        self.mark_dirty(rd);
                    }
                    return true;
                }
                self.get(RAX, rn, false);
                if half != 0 {
                    self.a.store(RBX, v(rd) + half, RAX);
                } else {
                    if !wide {
                        self.a.mov(false, RAX, RAX);
                    }
                    self.store_scalar_int(rd);
                }
                true
            }
            2 | 3 if mode == 0 && kind < 2 => {
                self.get(RAX, rn, false);
                self.from_int(w, pc, double, wide, op == 2)
            }
            0 | 1 if kind < 2 => {
                let mode = [NEAREST, UP, DOWN, TRUNCATE][mode as usize];
                self.to_int(w, pc, double, op == 0, mode, false)
            }
            _ => false,
        }
    }

    /// Converts RAX, which has 64 bits if `wide`.
    pub(super) fn from_int(&mut self, w: u32, pc: u64, double: bool, mut wide: bool, signed: bool) -> bool {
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
        self.store_vec(reg(w, 0), true);
        self.cold_path(jumps, w, pc);
        true
    }

    /// SCVTF from a vector register.
    fn convert_scalar_lane(&mut self, w: u32, double: bool, signed: bool) -> bool {
        self.a.rm(double, &[0x8b], RAX, RBX, v(reg(w, 5)));
        self.from_int(w, 0, double, double, signed)
    }

    /// Converts to an integer in a general register, or in a vector register if `lane`.
    pub(super) fn to_int(&mut self, w: u32, pc: u64, double: bool, signed: bool, mode: u8, lane: bool) -> bool {
        self.to_int_scaled(w, pc, double, signed, mode, lane, 0)
    }

    /// Multiplies by a power of two first, for numbers with a fraction.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn to_int_scaled(
        &mut self,
        w: u32,
        pc: u64,
        double: bool,
        signed: bool,
        mode: u8,
        lane: bool,
        exponent: i32,
    ) -> bool {
        let (rd, rn) = (reg(w, 0), reg(w, 5));
        let wide = if lane { double } else { bit(w, 31) };
        if !lane && rd == 31 || mode != TRUNCATE && !self.features.sse4 {
            return false;
        }
        // Allocation comes before the first jump, so that both paths agree on it.
        let dst = if lane { RAX } else { self.host(rd, false) };
        let mut jumps = Vec::new();
        self.load_scalar(0, rn, double);
        if exponent != 0 {
            self.scale(double, exponent);
        }
        if mode != TRUNCATE {
            self.round_scalar(double, mode);
        }
        self.a.sse(scalar(double), wide || !signed, &[0x0f, 0x2c], RAX, 0);
        // The host returns the smallest integer for everything that does not fit.
        if signed {
            self.a.alu_imm(wide, Alu::Cmp, RAX, 1);
            jumps.push(self.a.jump_if(cc::O));
        } else if wide {
            self.a.test(true, RAX, RAX);
            jumps.push(self.a.jump_if(cc::S));
        } else {
            self.a.mov(true, RCX, RAX);
            self.a.shift_imm(true, 5, RCX, 32);
            jumps.push(self.a.jump_if(cc::NE));
        }
        if lane {
            self.store_scalar_int(rd);
            self.cold_path(jumps, w, pc);
        } else {
            let save = self.cached(true);
            self.a.mov(true, dst, RAX);
            self.mark_dirty(rd);
            self.cold_path_saving(jumps, save, w, pc);
        }
        true
    }

    fn scalar_mul_add(&mut self, w: u32, pc: u64) -> bool {
        if bit(w, 23) || !self.features.fma {
            return false;
        }
        let double = bit(w, 22);
        let op = match (bit(w, 21), bit(w, 15)) {
            (false, false) => 0xb9,
            (false, true) => 0xbd,
            (true, false) => 0xbf,
            (true, true) => 0xbb,
        };
        let jumps = Vec::new();
        self.load_scalar(0, reg(w, 10), double);
        self.load_scalar(1, reg(w, 5), double);
        self.load_scalar(2, reg(w, 16), double);
        self.a.fma(double, op, 0, 1, 2);
        self.finish_scalar(w, pc, double, jumps)
    }

    // Vectors.

    fn three_same(&mut self, w: u32, pc: u64) -> bool {
        let (rd, rn, rm) = (reg(w, 0), reg(w, 5), reg(w, 16));
        let (full, u, size, op) = (bit(w, 30), bit(w, 29), bits(w, 22, 2) as usize, bits(w, 11, 5));
        if op >= 0x18 {
            return self.three_same_float(w, pc);
        }
        if op == 3 {
            return self.logic(w);
        }
        if size == 3 && !full {
            return false;
        }
        let sse4 = self.features.sse4;
        // The operation, whether its operands are swapped, and whether its result is inverted.
        let (code, swap, invert): (&[u8], bool, bool) = match (op, u) {
            (0x10, false) => (&[0x0f, [0xfc, 0xfd, 0xfe, 0xd4][size]], false, false),
            (0x10, true) => (&[0x0f, [0xf8, 0xf9, 0xfa, 0xfb][size]], false, false),
            (0x11, true) if size == 3 && sse4 => (&[0x0f, 0x38, 0x29], false, false),
            (0x11, true) if size < 3 => (&[0x0f, [0x74, 0x75, 0x76][size]], false, false),
            (0x06 | 0x07, false) if size == 3 && sse4 => (&[0x0f, 0x38, 0x37], op == 7, op == 7),
            (0x06 | 0x07, false) if size < 3 => (&[0x0f, [0x64, 0x65, 0x66][size]], op == 7, op == 7),
            (0x0c, false) if size < 3 && sse4 => {
                (&[&[0x0f, 0x38, 0x3c][..], &[0x0f, 0xee], &[0x0f, 0x38, 0x3d]][size], false, false)
            }
            (0x0d, false) if size < 3 && sse4 => {
                (&[&[0x0f, 0x38, 0x38][..], &[0x0f, 0xea], &[0x0f, 0x38, 0x39]][size], false, false)
            }
            (0x0c, true) if size < 3 && sse4 => {
                (&[&[0x0f, 0xde][..], &[0x0f, 0x38, 0x3e], &[0x0f, 0x38, 0x3f]][size], false, false)
            }
            (0x0d, true) if size < 3 && sse4 => {
                (&[&[0x0f, 0xda][..], &[0x0f, 0x38, 0x3a], &[0x0f, 0x38, 0x3b]][size], false, false)
            }
            (0x12, _) if size == 1 => (&[0x0f, 0xd5], false, false),
            (0x12, _) if size == 2 && sse4 => (&[0x0f, 0x38, 0x40], false, false),
            (0x13, false) if size == 1 => (&[0x0f, 0xd5], false, false),
            (0x13, false) if size == 2 && sse4 => (&[0x0f, 0x38, 0x40], false, false),
            _ => return false,
        };
        self.load_vec(0, if swap { rm } else { rn }, full);
        self.load_vec(1, if swap { rn } else { rm }, full);
        self.a.sse(P66, false, code, 0, 1);
        if op == 0x12 {
            // Multiply and accumulate.
            self.a.sse(NONE, false, &[0x0f, 0x28], 1, 0);
            self.load_vec(0, rd, full);
            let code = if u { [0xf8, 0xf9, 0xfa] } else { [0xfc, 0xfd, 0xfe] }[size];
            self.a.sse(P66, false, &[0x0f, code], 0, 1);
        }
        if invert {
            self.invert();
        }
        self.store_vec(rd, full);
        true
    }

    /// Inverts XMM0. Uses XMM1.
    pub(super) fn invert(&mut self) {
        self.a.sse(P66, false, &[0x0f, 0x76], 1, 1);
        self.a.sse(P66, false, &[0x0f, 0xef], 0, 1);
    }

    fn logic(&mut self, w: u32) -> bool {
        const AND: &[u8] = &[0x0f, 0xdb];
        const AND_NOT: &[u8] = &[0x0f, 0xdf];
        const OR: &[u8] = &[0x0f, 0xeb];
        const XOR: &[u8] = &[0x0f, 0xef];
        let (rd, rn, rm, full) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30));
        let kind = (bit(w, 29), bits(w, 22, 2));
        match kind {
            (false, 2) if rn == rm => self.load_vec(0, rn, full),
            (false, 0 | 2) | (true, 0) => {
                self.load_vec(0, rn, full);
                self.load_vec(1, rm, full);
                self.a.sse(P66, false, [AND, XOR, OR][if kind.0 { 1 } else { kind.1 as usize }], 0, 1);
            }
            (false, op) => {
                // BIC and ORN, with the second operand inverted.
                self.load_vec(0, rm, full);
                self.load_vec(1, rn, full);
                if op == 1 {
                    self.a.sse(P66, false, AND_NOT, 0, 1);
                } else {
                    self.a.sse(NONE, false, &[0x0f, 0x28], 2, 1);
                    self.invert();
                    self.a.sse(P66, false, OR, 0, 2);
                }
            }
            (true, op) => {
                // All of these take bits of `yes` where `mask` is set and of `no` elsewhere.
                let (mask, yes, no) = [(rd, rn, rm), (rm, rn, rd), (rm, rd, rn)][op as usize - 1];
                self.load_vec(0, yes, full);
                self.load_vec(1, no, full);
                self.load_vec(2, mask, full);
                self.a.sse(P66, false, XOR, 0, 1);
                self.a.sse(P66, false, AND, 0, 2);
                self.a.sse(P66, false, XOR, 0, 1);
            }
        }
        self.store_vec(rd, full);
        true
    }

    fn three_same_float(&mut self, w: u32, pc: u64) -> bool {
        let (rd, rn, rm) = (reg(w, 0), reg(w, 5), reg(w, 16));
        let (full, u, alternate, double) = (bit(w, 30), bit(w, 29), bit(w, 23), bit(w, 22));
        if double && !full {
            return false;
        }
        let op = match (bits(w, 11, 5), u, alternate) {
            (0x1a, false, false) => 0x58,
            (0x1a, false, true) => 0x5c,
            (0x1b, true, false) => 0x59,
            (0x1f, true, false) => 0x5e,
            (0x19, false, _) => {
                if !self.features.fma {
                    return false;
                }
                let jumps = Vec::new();
                self.load_vec(2, rm, full);
                return self.packed_mul_add(w, pc, double, alternate, jumps);
            }
            (0x1c, _, _) if u || !alternate => {
                // Comparisons. Greater is less with the operands swapped, which is false for NaNs as it should be.
                let jumps = Vec::new();
                let (a, b, kind) = if u { (rm, rn, if alternate { 1 } else { 2 }) } else { (rn, rm, 0) };
                self.load_vec(0, a, full);
                self.load_vec(1, b, full);
                self.a.sse(packed(double), false, &[0x0f, 0xc2], 0, 1);
                self.a.byte(kind);
                self.store_vec(rd, full);
                self.cold_path(jumps, w, pc);
                return true;
            }
            _ => return false,
        };
        let jumps = Vec::new();
        self.load_vec(0, rn, full);
        self.load_vec(1, rm, full);
        self.a.sse(packed(double), false, &[0x0f, op], 0, 1);
        if op == 0x5e && !full {
            // The unused half was zero divided by zero.
            self.a.sse(PF3, false, &[0x0f, 0x7e], 0, 0);
        }
        self.finish_vector(w, pc, double, jumps)
    }

    /// `rd` plus or minus `rn` times XMM2.
    fn packed_mul_add(&mut self, w: u32, pc: u64, double: bool, sub: bool, jumps: Vec<Jump>) -> bool {
        self.load_vec(0, reg(w, 0), bit(w, 30));
        self.load_vec(1, reg(w, 5), bit(w, 30));
        self.a.fma(double, if sub { 0xbc } else { 0xb8 }, 0, 1, 2);
        self.finish_vector(w, pc, double, jumps)
    }

    fn by_element(&mut self, w: u32, pc: u64) -> bool {
        let (full, double) = (bit(w, 30), bit(w, 22));
        let op = bits(w, 12, 4);
        let known = matches!((op, bit(w, 29)), (9 | 1 | 5, false)) && bit(w, 23);
        if !known || double && (!full || bit(w, 21)) || op != 9 && !self.features.fma {
            return false;
        }
        let (high, low) = (bits(w, 11, 1), bits(w, 21, 1));
        let at = if double { high as i32 * 8 } else { (high << 1 | low) as i32 * 4 };
        let jumps = Vec::new();
        // Copies the element to all lanes.
        self.a.sse_mem(scalar(double), false, &[0x0f, 0x10], 2, RBX, v(reg(w, 16)) + at);
        self.a.sse(packed(double), false, &[0x0f, 0xc6], 2, 2);
        self.a.byte(0);
        if op != 9 {
            return self.packed_mul_add(w, pc, double, op == 5, jumps);
        }
        self.load_vec(0, reg(w, 5), full);
        self.a.sse(packed(double), false, &[0x0f, 0x59], 0, 2);
        if !full {
            // Infinity times the zeros above would be NaN.
            self.a.sse(PF3, false, &[0x0f, 0x7e], 0, 0);
        }
        self.finish_vector(w, pc, double, jumps)
    }

    fn copy(&mut self, w: u32) -> bool {
        let (rd, rn, full) = (reg(w, 0), reg(w, 5), bit(w, 30));
        let (imm5, imm4) = (bits(w, 16, 5), bits(w, 11, 4));
        let size = imm5.trailing_zeros();
        if size > 3 {
            return false;
        }
        let at = |guest: u8, index: u32| v(guest) + (index << size) as i32;
        let element = at(rn, imm5 >> (size + 1));
        let load: &[u8] = [&[0x0f, 0xb6][..], &[0x0f, 0xb7], &[0x8b], &[0x8b]][size as usize];
        let store = |b: &mut Block, disp: i32| {
            if size == 1 {
                b.a.byte(P66);
            }
            b.a.rm(size == 3, if size == 0 { &[0x88] } else { &[0x89] }, RAX, RBX, disp);
        };
        if bit(w, 29) {
            // INS from another vector.
            if !full {
                return false;
            }
            self.a.rm(size == 3, load, RAX, RBX, at(rn, imm4 >> size));
            store(self, at(rd, imm5 >> (size + 1)));
            return true;
        }
        match imm4 {
            0 | 1 if size < 3 || full => {
                if imm4 == 0 {
                    self.a.rm(size == 3, load, RAX, RBX, element);
                } else {
                    self.get(RAX, rn, false);
                }
                self.a.sse(P66, true, &[0x0f, 0x6e], 0, RAX);
                if size == 0 {
                    self.a.sse(P66, false, &[0x0f, 0x60], 0, 0);
                }
                if size <= 1 {
                    self.a.sse(P66, false, &[0x0f, 0x61], 0, 0);
                }
                self.a.sse(P66, false, &[0x0f, 0x70], 0, 0);
                self.a.byte(if size == 3 { 0x44 } else { 0 });
                self.store_vec(rd, full);
            }
            3 if full => {
                self.get(RAX, rn, false);
                store(self, at(rd, imm5 >> (size + 1)));
            }
            7 if (size == 3) == full => {
                if rd != 31 {
                    let dst = self.host(rd, false);
                    self.a.rm(size == 3, load, dst, RBX, element);
                    self.mark_dirty(rd);
                }
            }
            5 if size < 2 || size == 2 && full => {
                if rd != 31 {
                    let dst = self.host(rd, false);
                    let load: &[u8] = [&[0x0f, 0xbe][..], &[0x0f, 0xbf], &[0x63]][size as usize];
                    self.a.rm(full, load, dst, RBX, element);
                    self.mark_dirty(rd);
                }
            }
            _ => return false,
        }
        true
    }

    fn permute(&mut self, w: u32) -> bool {
        let (rd, rn, rm, full) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30));
        let (size, op) = (bits(w, 22, 2) as u8, bits(w, 12, 3));
        if size == 3 && !full {
            return false;
        }
        // With two lanes, all of these are the same as a ZIP.
        let two = size == if full { 3 } else { 2 };
        let high = op >> 2 != 0;
        match op & 3 {
            1 if size == 2 && full => {
                self.load_vec(0, rn, true);
                self.load_vec(1, rm, true);
                self.a.sse(NONE, false, &[0x0f, 0xc6], 0, 1);
                self.a.byte(if high { 0xdd } else { 0x88 });
            }
            3 => self.zip(rn, rm, size, full, high),
            1 | 2 if two => self.zip(rn, rm, size, full, high),
            _ => return false,
        }
        self.store_vec(rd, full);
        true
    }

    fn zip(&mut self, rn: u8, rm: u8, size: u8, full: bool, high: bool) {
        self.load_vec(0, rn, full);
        self.load_vec(1, rm, full);
        let low = [0x60, 0x61, 0x62, 0x6c][size as usize];
        let code = match (high && full, size) {
            (false, _) => low,
            (true, 3) => 0x6d,
            (true, _) => low + 8,
        };
        self.a.sse(P66, false, &[0x0f, code], 0, 1);
        if high && !full {
            self.a.sse(P66, false, &[0x0f, 0x73], 3, 0);
            self.a.byte(8);
        }
    }

    /// EXT of whole registers.
    fn extract(&mut self, w: u32) -> bool {
        if !self.features.sse4 {
            return false;
        }
        self.load_vec(0, reg(w, 16), true);
        self.load_vec(1, reg(w, 5), true);
        self.a.sse(P66, false, &[0x0f, 0x3a, 0x0f], 0, 1);
        self.a.byte(bits(w, 11, 4) as u8);
        self.store_vec(reg(w, 0), true);
        true
    }

    fn shift_immediate(&mut self, w: u32) -> bool {
        let (rd, rn, full, u) = (reg(w, 0), reg(w, 5), bit(w, 30), bit(w, 29));
        let immediate = bits(w, 16, 7);
        let size = (immediate >> 3).ilog2();
        let width = 8 << size;
        let left = immediate - width;
        // Shift instructions, from 16-bit lanes.
        let shift = |b: &mut Block, size: u32, digit: u8, amount: u32| {
            b.a.sse(P66, false, &[0x0f, 0x70 + size as u8], digit, 0);
            b.a.byte(amount as u8);
        };
        match bits(w, 11, 5) {
            0 if size > 0 && (u || size < 3) && (size < 3 || full) => {
                self.load_vec(0, rn, full);
                shift(self, size, if u { 2 } else { 4 }, width - left);
            }
            0x0a if !u && size > 0 && (size < 3 || full) => {
                self.load_vec(0, rn, full);
                shift(self, size, 6, left);
            }
            0x14 if size < 3 && self.features.sse4 => {
                // Widening, from the upper half for the second form.
                self.a.sse_mem(PF3, false, &[0x0f, 0x7e], 0, RBX, v(rn) + if full { 8 } else { 0 });
                let code = [0x20, 0x23, 0x25][size as usize] + if u { 0x10 } else { 0 };
                self.a.sse(P66, false, &[0x0f, 0x38, code], 0, 0);
                if left != 0 {
                    shift(self, size + 1, 6, left);
                }
                self.store_vec(rd, true);
                return true;
            }
            _ => return false,
        }
        self.store_vec(rd, full);
        true
    }

    fn two_registers(&mut self, w: u32, pc: u64) -> bool {
        let (rd, rn, full, u) = (reg(w, 0), reg(w, 5), bit(w, 30), bit(w, 29));
        let (size, op) = (bits(w, 22, 2), bits(w, 12, 5));
        let double = size & 1 != 0;
        match (op, u, size) {
            // NOT
            (5, true, 0) => {
                self.load_vec(0, rn, full);
                self.invert();
                self.store_vec(rd, full);
                true
            }
            _ if bits(w, 16, 1) == 0 && op != 0x0f || bits(w, 17, 4) != 0 => false,
            // XTN, which reads whole registers.
            (0x12, false, 0..=2) => {
                self.load_vec(0, rn, true);
                match size {
                    2 => {
                        self.a.sse(P66, false, &[0x0f, 0x70], 0, 0);
                        self.a.byte(0x08);
                    }
                    1 => {
                        for digit in [6, 4] {
                            self.a.sse(P66, false, &[0x0f, 0x72], digit, 0);
                            self.a.byte(16);
                        }
                        self.a.sse(P66, false, &[0x0f, 0x6b], 0, 0);
                    }
                    _ => {
                        for digit in [6, 2] {
                            self.a.sse(P66, false, &[0x0f, 0x71], digit, 0);
                            self.a.byte(8);
                        }
                        self.a.sse(P66, false, &[0x0f, 0x67], 0, 0);
                    }
                }
                if full {
                    // XTN2 keeps the lower half.
                    self.a.sse_mem(P66, false, &[0x0f, 0xd6], 0, RBX, v(rd) + 8);
                } else {
                    self.store_vec(rd, false);
                }
                true
            }
            // SCVTF
            (0x1d, false, 0) => {
                self.load_vec(0, rn, full);
                self.a.sse(NONE, false, &[0x0f, 0x5b], 0, 0);
                self.store_vec(rd, full);
                true
            }
            // FCVTZS
            (0x1b, false, 2) => {
                let mut jumps = Vec::new();
                self.load_vec(0, rn, full);
                self.a.sse(PF3, false, &[0x0f, 0x5b], 0, 0);
                // Lanes that did not fit are the smallest integer.
                self.a.sse(P66, false, &[0x0f, 0x76], 2, 2);
                self.a.sse(P66, false, &[0x0f, 0x72], 6, 2);
                self.a.byte(31);
                self.a.sse(P66, false, &[0x0f, 0x76], 2, 0);
                jumps.push(self.check_lanes());
                self.store_vec(rd, full);
                self.cold_path(jumps, w, pc);
                true
            }
            // FSQRT
            (0x1f, true, 2 | 3) if full || !double => {
                let jumps = Vec::new();
                self.load_vec(0, rn, full);
                self.a.sse(packed(double), false, &[0x0f, 0x51], 0, 0);
                self.finish_vector(w, pc, double, jumps)
            }
            _ => false,
        }
    }
}
