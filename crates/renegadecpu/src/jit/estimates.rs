// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/estimates.rs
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

//! FRSQRTE and FRECPE: rough values of 1/√x and 1/x, which games make better with a few steps of their own. ARM64 defines
//! them with a table, which has the exact result for the middle of each part of the numbers, rounded to eight bits. Hosts
//! calculate exactly, so they get the same without a table.

use super::asm::RAX;
use super::emit::Block;
use super::vector::{bit, bits, reg, NONE, P66};

impl Block {
    /// `false` if this is something else.
    pub(super) fn estimates(&mut self, w: u32, pc: u64) -> bool {
        let is_scalar = w & 0xdfff_fc00 == 0x5ea1_d800;
        if !is_scalar && w & 0x9fff_fc00 != 0x0ea1_d800 {
            return false;
        }
        let (rd, full, is_root) = (reg(w, 0), bit(w, 30) && !is_scalar, bit(w, 29));
        debug_assert_eq!(bits(w, 22, 2), 2);
        self.load_vec(0, reg(w, 5), full);
        if !full {
            // The other lanes should not be special.
            self.op(&[0x0f, 0x70], 0, 0);
            self.a.byte(if is_scalar { 0 } else { 0x44 });
        }
        // Negative numbers, zeros, very small ones, infinity, NaNs, and those with a result that is very small.
        const LEAST: u64 = 0x0080_0000;
        let most = if is_root { 0x7f7f_ffff } else { 0x7e7f_ffff };
        self.splat(2, 2, LEAST);
        self.op(&[0x0f, 0x66], 2, 0);
        self.copy_xmm(1, 0);
        self.splat(3, 2, most);
        self.op(&[0x0f, 0x66], 1, 3);
        self.op(&[0x0f, 0xeb], 2, 1);
        let jump = self.check_lanes();
        // The middle of its part.
        let half: u32 = if is_root { 1 << 15 } else { 1 << 14 };
        self.splat(1, 2, !(half * 2 - 1) as u64);
        self.op(&[0x0f, 0xdb], 0, 1);
        self.splat(1, 2, half as u64);
        self.op(&[0x0f, 0xeb], 0, 1);
        if is_root {
            self.a.sse(NONE, false, &[0x0f, 0x51], 0, 0);
        }
        self.splat(1, 2, 1f32.to_bits() as u64);
        self.a.sse(NONE, false, &[0x0f, 0x5e], 1, 0);
        // Rounds to eight bits.
        self.splat(0, 2, 1 << 14);
        self.op(&[0x0f, 0xfe], 0, 1);
        self.splat(1, 2, 0xffff_8000);
        self.op(&[0x0f, 0xdb], 0, 1);
        if is_scalar {
            self.a.sse(P66, false, &[0x0f, 0x7e], 0, RAX);
            self.store_scalar_int(rd);
        } else {
            self.store_vec(rd, full);
        }
        self.cold_path(vec![jump], w, pc);
        true
    }
}
