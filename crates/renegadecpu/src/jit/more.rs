// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/more.rs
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

//! Fast paths that only large games turned out to need: sums and extremes of pairs, steps towards 1/x and 1/√x, products
//! that are cut to their upper half, and swapped bytes in parts of a register.

use super::asm::{Alu, Jump, RAX, RBX, RCX, RDX};
use super::emit::{v, Block, HostFlags};
use super::vector::{bit, bits, packed, reg, scalar, NONE, P66, PF3};
use crate::decode::{Inst, Unary};

const PAIRS_EVEN: u8 = 0x88;
const PAIRS_ODD: u8 = 0xdd;

impl Block {
    /// Byte swaps in halves and quarters. `false` if it is something else.
    pub(super) fn swapped_parts(&mut self, inst: &Inst) -> bool {
        let Inst::Unary { wide, op: op @ (Unary::Rev16 | Unary::Rev32), rd, rn } = *inst else { return false };
        self.get(RAX, rn, false);
        if op == Unary::Rev32 {
            // All bytes around, and then the halves back.
            self.a.rr(wide, &[0x0f], 1, RAX);
            if wide {
                self.a.shift_imm(true, 0, RAX, 32);
            }
        } else {
            self.a.mov(wide, RCX, RAX);
            self.a.shift_imm(wide, 5, RCX, 8);
            self.a.mov_imm(RDX, if wide { 0x00ff_00ff_00ff_00ff } else { 0x00ff_00ff });
            self.a.alu(wide, Alu::And, RCX, RDX);
            self.a.alu(wide, Alu::And, RAX, RDX);
            self.a.shift_imm(wide, 4, RAX, 8);
            self.a.alu(wide, Alu::Or, RAX, RCX);
        }
        self.flags = HostFlags::Unknown;
        self.set(rd, RAX, false);
        true
    }

    /// Emits what neither `vector` nor `lanes` know. `false` if there is no fast path here either.
    pub(super) fn more_vectors(&mut self, w: u32, pc: u64) -> bool {
        if !self.features.sse4 {
            return false;
        }
        let done = if w & 0x9f20_0400 == 0x0e20_0400 {
            match bits(w, 11, 5) {
                2 | 0x16 => self.halves_of_products(w),
                0x18.. => self.more_floats(w, pc),
                _ => false,
            }
        } else if w & 0xff80_0400 == 0x5f80_0000 {
            self.scalar_by_element(w, pc)
        } else {
            false
        };
        if done {
            self.flags = HostFlags::Unknown;
        }
        done
    }

    /// Rounded signed averages, and SQDMULH and SQRDMULH.
    fn halves_of_products(&mut self, w: u32) -> bool {
        let (rd, rn, rm, full, u) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30), bit(w, 29));
        let (size, average) = (bits(w, 22, 2), bits(w, 11, 5) == 2);
        if if average { u || size > 1 } else { size != 1 } {
            return false;
        }
        self.load_vec(0, rn, full);
        self.load_vec(1, rm, full);
        if average {
            // The host only has this for numbers without signs.
            self.splat(2, size, 0x80 << (size * 8));
            self.op(&[0x0f, 0xef], 0, 2);
            self.op(&[0x0f, 0xef], 1, 2);
            self.op(&[0x0f, [0xe0, 0xe3][size as usize]], 0, 1);
            self.op(&[0x0f, 0xef], 0, 2);
            self.store_vec(rd, full);
            return true;
        }
        if u {
            self.op(&[0x0f, 0x38, 0x0b], 0, 1);
        } else {
            // Twice the upper half, and the highest bit of the lower one.
            self.copy_xmm(2, 0);
            self.op(&[0x0f, 0xe5], 0, 1);
            self.op(&[0x0f, 0xd5], 2, 1);
            self.op(&[0x0f, 0x71], 2, 2);
            self.a.byte(15);
            self.op(&[0x0f, 0xfd], 0, 0);
            self.op(&[0x0f, 0xeb], 0, 2);
        }
        // Only the smallest number times itself does not fit, and nothing else gives this result.
        self.splat(2, 1, 0x8000);
        self.op(&[0x0f, 0x75], 2, 0);
        self.op(&[0x0f, 0xef], 0, 2);
        self.op(&[0x0f, 0x76], 1, 1);
        self.op(&[0x0f, 0xef], 2, 1);
        self.note_saturation();
        self.store_vec(rd, full);
        true
    }

    fn more_floats(&mut self, w: u32, pc: u64) -> bool {
        let (rd, rn, rm) = (reg(w, 0), reg(w, 5), reg(w, 16));
        let (full, u, alternate, double) = (bit(w, 30), bit(w, 29), bit(w, 23), bit(w, 22));
        if double && !full {
            return false;
        }
        let p = packed(double);
        match (bits(w, 11, 5), u) {
            (0x1a, true) if alternate => {
                self.load_vec(0, rn, full);
                self.load_vec(1, rm, full);
                self.a.sse(p, false, &[0x0f, 0x5c], 0, 1);
                self.without_signs(0, double);
                self.finish_vector(w, pc, double, Vec::new())
            }
            (0x1a, true) => {
                self.load_pairs(rn, rm, full, double);
                self.a.sse(p, false, &[0x0f, 0x58], 0, 1);
                self.finish_vector(w, pc, double, Vec::new())
            }
            (0x18 | 0x1e, _) => {
                if u {
                    self.load_pairs(rn, rm, full, double);
                } else {
                    self.load_vec(0, rn, full);
                    self.load_vec(1, rm, full);
                }
                self.copy_xmm(2, 0);
                self.a.sse(p, false, &[0x0f, 0xc2], 2, 1);
                self.a.byte(3);
                let jumps = vec![self.check_lanes()];
                // The host takes the second of two zeros, whatever their signs are. Both orders together know better.
                let (code, join) = if alternate { (0x5d, 0xeb) } else { (0x5f, 0xdb) };
                self.copy_xmm(2, 1);
                self.a.sse(p, false, &[0x0f, code], 2, 0);
                self.a.sse(p, false, &[0x0f, code], 0, 1);
                self.op(&[0x0f, join], 0, 2);
                self.store_vec(rd, full);
                self.cold_path(jumps, w, pc);
                true
            }
            (0x1d, true) => {
                // Greater is less with the operands swapped, which is false for NaNs as it should be.
                self.load_vec(0, rm, full);
                self.load_vec(1, rn, full);
                self.without_signs(0, double);
                self.without_signs(1, double);
                self.a.sse(p, false, &[0x0f, 0xc2], 0, 1);
                self.a.byte(if alternate { 1 } else { 2 });
                self.store_vec(rd, full);
                true
            }
            (0x1f, false) if self.features.fma => {
                let size = 2 + double as u32;
                let constant = |single: f32| if double { (single as f64).to_bits() } else { single.to_bits() as u64 };
                self.splat(0, size, constant(if alternate { 3.0 } else { 2.0 }));
                self.load_vec(1, rn, full);
                self.load_vec(2, rm, full);
                self.a.fma(double, 0xbc, 0, 1, 2);
                if !alternate {
                    return self.finish_vector(w, pc, double, Vec::new());
                }
                // Halving is exact unless it was too large before. What is not finite is not even equal after taking it
                // away from itself.
                self.copy_xmm(2, 0);
                self.a.sse(p, false, &[0x0f, 0x5c], 2, 2);
                self.a.sse(p, false, &[0x0f, 0xc2], 2, 2);
                self.a.byte(3);
                let jumps = vec![self.check_lanes()];
                self.splat(1, size, constant(0.5));
                self.a.sse(p, false, &[0x0f, 0x59], 0, 1);
                self.store_vec(rd, full);
                self.cold_path(jumps, w, pc);
                true
            }
            _ => false,
        }
    }

    /// Loads the first of each pair to XMM0 and the second to XMM1.
    fn load_pairs(&mut self, rn: u8, rm: u8, full: bool, double: bool) {
        self.load_vec(0, rn, full);
        self.load_vec(2, rm, full);
        if double {
            self.copy_xmm(1, 0);
            self.op(&[0x0f, 0x14], 0, 2);
            self.op(&[0x0f, 0x15], 1, 2);
        } else if full {
            self.copy_xmm(1, 0);
            self.a.sse(NONE, false, &[0x0f, 0xc6], 0, 2);
            self.a.byte(PAIRS_EVEN);
            self.a.sse(NONE, false, &[0x0f, 0xc6], 1, 2);
            self.a.byte(PAIRS_ODD);
        } else {
            self.a.sse(NONE, false, &[0x0f, 0x14], 0, 2);
            self.a.sse(P66, false, &[0x0f, 0x70], 1, 0);
            self.a.byte(0xee);
            // What is above does not count, and must not look like a NaN.
            self.a.sse(PF3, false, &[0x0f, 0x7e], 0, 0);
            self.a.sse(PF3, false, &[0x0f, 0x7e], 1, 1);
        }
    }

    pub(super) fn without_signs(&mut self, xmm: u8, double: bool) {
        for kind in [6, 2] {
            // Shifts one bit to the left and back.
            self.op(&[0x0f, if double { 0x73 } else { 0x72 }], kind, xmm);
            self.a.byte(1);
        }
    }

    /// Scalar FMUL, FMLA and FMLS with one lane of a vector.
    fn scalar_by_element(&mut self, w: u32, pc: u64) -> bool {
        let (rd, double) = (reg(w, 0), bit(w, 22));
        let op = bits(w, 12, 4);
        if !matches!(op, 1 | 5 | 9) || double && bit(w, 21) || op != 9 && !self.features.fma {
            return false;
        }
        let (high, low) = (bits(w, 11, 1), bits(w, 21, 1));
        let at = if double { high as i32 * 8 } else { (high << 1 | low) as i32 * 4 };
        let load = |b: &mut Block, xmm: u8, from: i32| b.a.sse_mem(scalar(double), false, &[0x0f, 0x10], xmm, RBX, from);
        load(self, 2, v(reg(w, 16)) + at);
        if op == 9 {
            load(self, 0, v(reg(w, 5)));
            self.a.sse(scalar(double), false, &[0x0f, 0x59], 0, 2);
        } else {
            load(self, 0, v(rd));
            load(self, 1, v(reg(w, 5)));
            self.a.fma(double, if op == 5 { 0xbd } else { 0xb9 }, 0, 1, 2);
        }
        let jumps: Vec<Jump> = vec![self.check_nan(double)];
        self.store_vec(rd, true);
        self.cold_path(jumps, w, pc);
        true
    }
}
