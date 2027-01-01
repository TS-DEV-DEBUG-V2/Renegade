// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/chained.rs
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

//! Scalar floats that depend on one another: FCCMP, which compares only if a comparison before had some result, and the
//! smaller or larger one of two numbers.

use super::asm::{cc, RBX};
use super::emit::{v, Block, HostFlags, FLAG_C, FLAG_N, FLAG_V, FLAG_Z};
use super::vector::{bit, bits, packed, reg, scalar, NONE};

impl Block {
    /// `false` if this is something else.
    pub(super) fn chained(&mut self, w: u32, pc: u64) -> bool {
        if w & 0xffa0_0c00 == 0x1e20_0400 {
            self.compare_if(w, pc);
        } else if w & 0xffa0_cc00 == 0x1e20_4800 {
            self.smaller_or_larger(w, pc);
        } else {
            return false;
        }
        self.flags = HostFlags::Unknown;
        true
    }

    /// FCCMP and FCCMPE. NaNs are left to the slow path.
    fn compare_if(&mut self, w: u32, pc: u64) {
        let (double, nzcv) = (bit(w, 22), bits(w, 0, 4) as u8);
        let skip = self.condition(bits(w, 12, 4) as u8).map(|cond| self.a.jump_if(cond ^ 1));
        self.a.sse_mem(scalar(double), false, &[0x0f, 0x10], 0, RBX, v(reg(w, 5)));
        self.a.sse_mem(packed(double), false, &[0x0f, 0x2e], 0, RBX, v(reg(w, 16)));
        let jump = self.a.jump_if(cc::P);
        for (cond, at) in [(cc::B, FLAG_N), (cc::E, FLAG_Z), (cc::AE, FLAG_C)] {
            self.a.rm(false, &[0x0f, 0x90 | cond], 0, RBX, at);
        }
        self.store_flag(FLAG_V, 0);
        if let Some(skip) = skip {
            let done = self.a.jump();
            self.a.land(skip);
            for (at, bit) in [(FLAG_N, 3), (FLAG_Z, 2), (FLAG_C, 1), (FLAG_V, 0)] {
                self.store_flag(at, nzcv >> bit & 1);
            }
            self.a.land(done);
        }
        self.cold_path(vec![jump], w, pc);
    }

    fn store_flag(&mut self, at: i32, value: u8) {
        self.a.rm(false, &[0xc6], 0, RBX, at);
        self.a.byte(value);
    }

    /// FMIN, FMAX, FMINNM and FMAXNM. Equal numbers are common, as programs limit things this way. Only zeros can be equal
    /// and still differ, and the host takes the second one then. So it does both orders, and the signs decide.
    fn smaller_or_larger(&mut self, w: u32, pc: u64) {
        let (double, is_smaller) = (bit(w, 22), bit(w, 12));
        let op = if is_smaller { 0x5d } else { 0x5f };
        for (xmm, guest) in [(0, reg(w, 5)), (1, reg(w, 16))] {
            self.a.sse_mem(scalar(double), false, &[0x0f, 0x10], xmm, RBX, v(guest));
        }
        self.a.sse(packed(double), false, &[0x0f, 0x2e], 0, 1);
        let jump = self.a.jump_if(cc::P);
        self.copy_xmm(2, 0);
        self.a.sse(scalar(double), false, &[0x0f, op], 0, 1);
        self.a.sse(scalar(double), false, &[0x0f, op], 1, 2);
        self.a.sse(NONE, false, &[0x0f, if is_smaller { 0x56 } else { 0x54 }], 0, 1);
        self.store_vec(reg(w, 0), true);
        self.cold_path(vec![jump], w, pc);
    }
}
