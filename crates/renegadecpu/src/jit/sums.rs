// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/sums.rs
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

//! Fast paths that open worlds turned out to need: comparisons of numbers with zero, sums of neighbors and of all lanes,
//! distances, and numbers with a fixed point.

use super::asm::{RAX, RBX};
use super::emit::{v, Block, HostFlags};
use super::vector::{bit, bits, packed, reg, scalar, NONE, P66, PF3};

const LESS: u8 = 1;
const LESS_OR_EQUAL: u8 = 2;

impl Block {
    /// `false` if there is no fast path here either.
    pub(super) fn sums(&mut self, w: u32, pc: u64) -> bool {
        let done = if w & 0x9fbf_0c00 == 0x0ea0_0800 {
            self.against_zero(w)
        } else if w & 0xbfe0_fc00 == 0x0e20_bc00 {
            self.neighbors(w)
        } else if w & 0xffff_fc00 == 0x4eb1_b800 {
            self.all_lanes(w)
        } else if w & 0xffa0_fc00 == 0x7ea0_d400 {
            self.distance(w, pc)
        } else if w & 0xbf80_fc00 == 0x0f00_fc00 {
            self.whole_numbers(w, pc)
        } else {
            false
        };
        if done {
            self.flags = HostFlags::Unknown;
        }
        done
    }

    /// FCMGT, FCMGE, FCMEQ, FCMLE and FCMLT. NaNs are never anything, on the host too.
    fn against_zero(&mut self, w: u32) -> bool {
        let (rd, rn, full, double) = (reg(w, 0), reg(w, 5), bit(w, 30), bit(w, 22));
        // Whether zero comes first, and how to compare.
        let (zero_first, how) = match (bits(w, 12, 4), bit(w, 29)) {
            (0xc, false) => (true, LESS),
            (0xc, true) => (true, LESS_OR_EQUAL),
            (0xd, false) => (true, 0),
            (0xd, true) => (false, LESS_OR_EQUAL),
            (0xe, false) => (false, LESS),
            _ => return false,
        };
        if double && !full {
            return false;
        }
        let (number, zero) = if zero_first { (1, 0) } else { (0, 1) };
        self.load_vec(number, rn, full);
        self.zero(zero);
        self.a.sse(packed(double), false, &[0x0f, 0xc2], 0, 1);
        self.a.byte(how);
        self.store_vec(rd, full);
        true
    }

    /// ADDP of bytes, which the host only has for larger lanes.
    fn neighbors(&mut self, w: u32) -> bool {
        let (rd, rn, rm, full) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30));
        self.load_vec(0, rn, full);
        self.load_vec(1, rm, full);
        if !full {
            self.op(&[0x0f, 0x6c], 0, 1);
        }
        self.splat(3, 1, 0xff);
        for xmm in 0..1 + full as u8 {
            self.copy_xmm(2, xmm);
            self.op(&[0x0f, 0x71], 2, 2);
            self.a.byte(8);
            self.op(&[0x0f, 0xfc], xmm, 2);
            self.op(&[0x0f, 0xdb], xmm, 3);
        }
        self.op(&[0x0f, 0x67], 0, if full { 1 } else { 0 });
        self.store_vec(rd, full);
        true
    }

    /// ADDV of four lanes.
    fn all_lanes(&mut self, w: u32) -> bool {
        self.load_vec(0, reg(w, 5), true);
        for order in [0x4e, 0xb1] {
            self.op(&[0x0f, 0x70], 1, 0);
            self.a.byte(order);
            self.op(&[0x0f, 0xfe], 0, 1);
        }
        self.a.sse(P66, false, &[0x0f, 0x7e], 0, RAX);
        self.store_scalar_int(reg(w, 0));
        true
    }

    /// Scalar FABD.
    fn distance(&mut self, w: u32, pc: u64) -> bool {
        let double = bit(w, 22);
        for (xmm, guest) in [(0, reg(w, 5)), (1, reg(w, 16))] {
            self.a.sse_mem(scalar(double), false, &[0x0f, 0x10], xmm, RBX, v(guest));
        }
        self.a.sse(scalar(double), false, &[0x0f, 0x5c], 0, 1);
        self.without_signs(0, double);
        let jump = self.check_nan(double);
        self.store_vec(reg(w, 0), true);
        self.cold_path(vec![jump], w, pc);
        true
    }

    /// FCVTZS of single numbers with some bits after the point.
    fn whole_numbers(&mut self, w: u32, pc: u64) -> bool {
        let (full, encoded) = (bit(w, 30), bits(w, 16, 7));
        if !(32..64).contains(&encoded) {
            return false;
        }
        self.load_vec(0, reg(w, 5), full);
        self.splat(1, 2, ((1u64 << (64 - encoded)) as f32).to_bits() as u64);
        self.a.sse(NONE, false, &[0x0f, 0x59], 0, 1);
        self.a.sse(PF3, false, &[0x0f, 0x5b], 0, 0);
        // Lanes that did not fit are the smallest integer.
        self.splat(2, 2, 1 << 31);
        self.op(&[0x0f, 0x76], 2, 0);
        let jump = self.check_lanes();
        self.store_vec(reg(w, 0), full);
        self.cold_path(vec![jump], w, pc);
        true
    }
}
