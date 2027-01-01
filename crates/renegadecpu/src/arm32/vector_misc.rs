// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/vector_misc.rs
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


//! Vector instructions with one operand, and those that move lanes around.

use super::arm::{bit, bits};
use super::transfer::{copy_lane, double, F0, F1, F2, OUT, OUT2};
use super::translate::Builder;
use super::vector::{names, three, two, Names};

const FULL: u32 = 1 << 30;

impl Builder {
    /// An operation with one operand.
    fn vector_two(&mut self, op: u32, d: u8, m: u8, full: bool, reads: bool) {
        let to = self.target(d, full);
        if reads && !full {
            self.vector_copy(OUT, d, false);
        }
        let from = self.vector_in(F0, m, full);
        self.w(two(op | if full { FULL } else { 0 }, to, from));
        self.vector_out(d, to, full);
    }

    pub(super) fn vector_misc(&mut self, w: u32) {
        let Names { d, m, full, .. } = names(w);
        let (group, op, size) = (bits(w, 16, 2), bits(w, 7, 4), bits(w, 18, 2));
        let sized = |op: u32| (op | size << 22, false);
        let (word, reads) = match (group, op) {
            (0, 0) => sized(0x0e20_0800),
            (0, 1) => sized(0x2e20_0800),
            (0, 2) => sized(0x0e20_1800),
            (0, 4) => sized(0x0e20_2800),
            (0, 5) => sized(0x2e20_2800),
            (0, 8) => sized(0x0e20_4800),
            (0, 9) => sized(0x2e20_4800),
            (0, 10) => sized(0x0e20_5800),
            (0, 11) => sized(0x2e20_5800),
            (0, 12) => (0x0e20_6800 | size << 22, true),
            (0, 13) => (0x2e20_6800 | size << 22, true),
            (0, 14) => sized(0x0e20_7800),
            (0, 15) => sized(0x2e20_7800),
            (1, op) => {
                let (number, real) = match op & 7 {
                    0 => (0x0e20_8800, 0x0ea0_c800),
                    1 => (0x2e20_8800, 0x2ea0_c800),
                    2 => (0x0e20_9800, 0x0ea0_d800),
                    3 => (0x2e20_9800, 0x2ea0_d800),
                    4 => (0x0e20_a800, 0x0ea0_e800),
                    6 => (0x0e20_b800, 0x0ea0_f800),
                    7 => (0x2e20_b800, 0x2ea0_f800),
                    _ => return self.undefined(),
                };
                if op & 8 == 0 {
                    sized(number)
                } else if size == 2 {
                    (real, false)
                } else {
                    return self.undefined();
                }
            }
            (2, 0) => return self.swap(d, m, full),
            (2, 1) => return self.both(d, m, full, size, 0x0e00_2800),
            (2, 2) => return self.both(d, m, full, size, 0x0e00_1800),
            (2, 3) => return self.both(d, m, full, size, 0x0e00_3800),
            (2, 4 | 5) => {
                // To half the size: what fits, or the nearest that does.
                let op = [0x0e21_2800, 0x2e21_2800, 0x0e21_4800, 0x2e21_4800][((op & 1) << 1 | full as u32) as usize];
                self.w(two(op | size << 22, OUT, m / 2));
                return self.vector_out(d, OUT, false);
            }
            (2, 6) if !full => {
                let from = self.vector_in(F0, m, false);
                return self.w(two(0x2e21_3800 | size << 22, d / 2, from));
            }
            (2, 8) => (0x0e21_8800, false),
            (2, 9) => (0x2e21_9800, false),
            (2, 10) => (0x2e21_8800, false),
            (2, 11) => (0x0ea1_9800, false),
            (2, 13) => (0x0e21_9800, false),
            (2, 15) => (0x0ea1_8800, false),
            (2, 12) if !full => {
                self.w(two(0x0e21_6800, OUT, m / 2));
                return self.vector_out(d, OUT, false);
            }
            (2, 14) if !full => {
                let from = self.vector_in(F0, m, false);
                return self.w(two(0x0e21_7800, d / 2, from));
            }
            (3, op) => {
                const TO_NEAREST_AWAY: u32 = 0x0e21_c800;
                let word = match op {
                    0..=7 => [TO_NEAREST_AWAY, 0x0e21_a800, 0x0ea1_a800, 0x0e21_b800][op as usize / 2] | (op & 1) << 29,
                    8 => 0x0ea1_c800,
                    9 => 0x2ea1_c800,
                    10 => 0x0ea1_d800,
                    11 => 0x2ea1_d800,
                    12 => 0x0e21_d800,
                    13 => 0x2e21_d800,
                    14 => 0x0ea1_b800,
                    _ => 0x2ea1_b800,
                };
                (word, false)
            }
            _ => return self.undefined(),
        };
        self.vector_two(word, d, m, full, reads);
    }

    fn swap(&mut self, d: u8, m: u8, full: bool) {
        self.vector_copy(OUT, d, full);
        let from = self.vector_in(F0, m, full);
        self.vector_out(d, from, full);
        self.vector_out(m, OUT, full);
    }

    /// Rearranges the lanes of two registers, and changes both. `first` makes the first half of the result.
    fn both(&mut self, d: u8, m: u8, full: bool, size: u32, first: u32) {
        let more = size << 22 | if full { FULL } else { 0 };
        let (one, two) = (self.vector_in(F0, d, full), self.vector_in(F1, m, full));
        self.w(three(first | more, OUT, one, two));
        self.w(three(first | more | 1 << 14, OUT2, one, two));
        self.vector_out(d, OUT, full);
        self.vector_out(m, OUT2, full);
    }

    /// VTBL and VTBX.
    pub(super) fn look_up(&mut self, w: u32) {
        // Two registers in a row.
        const TABLE: u8 = 24;
        let (d, first, m) = (double(w, 12, 22), double(w, 16, 7), double(w, 0, 5));
        let (count, keeps) = (bits(w, 8, 2) as u8 + 1, bit(w, 6));
        if first + count > 32 {
            return self.undefined();
        }
        if count & 1 != 0 {
            self.w(0x6f00_e400 | (TABLE + count / 2) as u32);
        }
        for i in 0..count {
            let from = first + i;
            self.w(copy_lane(3, TABLE + i / 2, i % 2, from / 2, from % 2));
        }
        let from = self.vector_in(F0, m, false);
        let more = if count > 2 { 1 << 13 } else { 0 };
        self.w(three(0x0e00_0000 | more, OUT, TABLE, from));
        if keeps {
            // Indices that are too large leave their byte alone.
            let limit = count as u32 * 8;
            self.w(0x0f00_e400 | (limit >> 5) << 16 | (limit & 31) << 5 | F2 as u32);
            self.w(three(0x2e20_3400, F2, F2, from));
            self.vector_copy(F1, d, false);
            self.w(three(0x2e60_1c00, F2, OUT, F1));
            return self.vector_out(d, F2, false);
        }
        self.vector_out(d, OUT, false);
    }

    /// VDUP from a lane.
    pub(super) fn repeat_lane(&mut self, w: u32) {
        let Names { d, m, full, .. } = names(w);
        let place = bits(w, 16, 4);
        if place & 7 == 0 {
            return self.undefined();
        }
        let size = place.trailing_zeros();
        let index = (place >> (size + 1)) + (m as u32 % 2) * (8 >> size);
        let to = self.target(d, full);
        let place = (index << 1 | 1) << size;
        self.w(two(0x0e00_0400 | if full { FULL } else { 0 } | place << 16, to, m / 2));
        self.vector_out(d, to, full);
    }
}
