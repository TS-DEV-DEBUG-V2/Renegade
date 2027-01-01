// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/vector.rs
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


//! Vector instructions. Most of them have a twin in ARM64 that only has its bits elsewhere.

use super::arm::{bit, bits};
use super::transfer::{double, F0, F1, F2, OUT};
use super::translate::Builder;

const FULL: u32 = 1 << 30;
const U: u32 = 1 << 29;

pub(super) fn three(op: u32, rd: u8, rn: u8, rm: u8) -> u32 {
    op | (rm as u32) << 16 | (rn as u32) << 5 | rd as u32
}

pub(super) fn two(op: u32, rd: u8, rn: u8) -> u32 {
    op | (rn as u32) << 5 | rd as u32
}

fn full_bit(full: bool) -> u32 {
    if full { FULL } else { 0 }
}

/// Where the registers of an instruction are.
pub(super) struct Names {
    pub d: u8,
    pub n: u8,
    pub m: u8,
    pub full: bool,
}

pub(super) fn names(w: u32) -> Names {
    Names { d: double(w, 12, 22), n: double(w, 16, 7), m: double(w, 0, 5), full: bit(w, 6) }
}

impl Builder {
    /// An operation with two operands. `reads` is whether it also uses what the result register had.
    fn vector_three(&mut self, op: u32, Names { d, n, m, full }: Names, reads: bool) {
        let to = self.target(d, full);
        if reads && !full {
            self.vector_copy(OUT, d, full);
        }
        let (n, m) = (self.vector_in(F0, n, full), self.vector_in(F1, m, full));
        self.w(three(op, to, n, m));
        self.vector_out(d, to, full);
    }

    pub(super) fn vector(&mut self, w: u32) {
        if !bit(w, 23) {
            return self.three_same(w);
        }
        if bit(w, 4) {
            return if bits(w, 19, 3) == 0 && !bit(w, 7) { self.vector_constant(w) } else { self.vector_shift(w) };
        }
        if bits(w, 20, 2) != 3 {
            return if bit(w, 6) { self.by_scalar(w) } else { self.three_different(w) };
        }
        if !bit(w, 24) {
            let names = names(w);
            return self.vector_three(0x2e00_0000 | full_bit(names.full) | bits(w, 8, 4) << 11, names, false);
        }
        if !bit(w, 11) {
            self.vector_misc(w)
        } else if bits(w, 10, 2) == 2 {
            self.look_up(w)
        } else if bits(w, 7, 5) == 0b11000 {
            self.repeat_lane(w)
        } else {
            self.undefined()
        }
    }

    fn three_same(&mut self, w: u32) {
        let mut names = names(w);
        let (unsigned, size) = (bit(w, 24), bits(w, 20, 2));
        let op = bits(w, 8, 4) << 1 | bits(w, 4, 1);
        // Operations on floating point have half of their name where others have the size.
        let (other, half) = (bit(w, 21), bit(w, 20));
        let float = |plain: u32| Some((plain, false));
        let found = match op {
            0x18 => None,
            0x19 if !unsigned => Some((if other { 0x0ea0_cc00 } else { 0x0e20_cc00 }, true)),
            0x1a => float(match (unsigned, other) {
                (false, false) => 0x0e20_d400,
                (false, true) => 0x0ea0_d400,
                (true, false) => 0x2e20_d400,
                (true, true) => 0x2ea0_d400,
            }),
            0x1b if unsigned && !other => float(0x2e20_dc00),
            0x1b if !unsigned => {
                // The product is rounded before it is added.
                if half {
                    return self.undefined();
                }
                let full = full_bit(names.full);
                let (n, m) = (self.vector_in(F0, names.n, names.full), self.vector_in(F1, names.m, names.full));
                self.w(three(0x2e20_dc00 | full, F2, n, m));
                let d = self.vector_in(F0, names.d, names.full);
                let to = self.target(names.d, names.full);
                self.w(three(if other { 0x0ea0_d400 } else { 0x0e20_d400 } | full, to, d, F2));
                return self.vector_out(names.d, to, names.full);
            }
            0x1c if !unsigned && !other => float(0x0e20_e400),
            0x1c if unsigned => float(if other { 0x2ea0_e400 } else { 0x2e20_e400 }),
            0x1d if unsigned => float(if other { 0x2ea0_ec00 } else { 0x2e20_ec00 }),
            0x1e => float(match (unsigned, other) {
                (false, false) => 0x0e20_f400,
                (false, true) => 0x0ea0_f400,
                (true, false) => 0x2e20_f400,
                (true, true) => 0x2ea0_f400,
            }),
            0x1f if unsigned => float(if other { 0x0ea0_c400 } else { 0x0e20_c400 }),
            0x1f => float(if other { 0x0ea0_fc00 } else { 0x0e20_fc00 }),
            0x0..=0x17 => {
                // Shifts have their operands the other way around.
                if matches!(op, 8..=11) {
                    std::mem::swap(&mut names.n, &mut names.m);
                }
                // These have the same number in ARM64. BSL, BIT, BIF, VABA, VMLA and VMLS need the old result.
                let reads = op == 3 && unsigned && size != 0 || matches!(op, 0x0f | 0x12);
                Some((0x0e20_0400 | if unsigned { U } else { 0 } | size << 22 | op << 11, reads))
            }
            _ => None,
        };
        let Some((word, reads)) = found else { return self.undefined() };
        if op >= 0x19 && half {
            // 16 bits.
            return self.undefined();
        }
        // One number of 64 bits is done as if there were two.
        let full = names.full || op < 0x18 && size == 3 && op != 3;
        self.vector_three(word | full_bit(full), names, reads);
    }

    fn vector_constant(&mut self, w: u32) {
        let Names { d, full, .. } = names(w);
        let imm = bits(w, 24, 1) << 7 | bits(w, 16, 3) << 4 | bits(w, 0, 4);
        let (mode, op) = (bits(w, 8, 4), bits(w, 5, 1));
        let word = 0x0f00_0400 | full_bit(full) | op << 29 | (imm >> 5) << 16 | mode << 12 | (imm & 31) << 5;
        let to = self.target(d, full);
        // VORR and VBIC change what is there.
        if mode & 1 != 0 && mode < 12 && !full {
            self.vector_copy(OUT, d, false);
        }
        self.w(word | to as u32);
        self.vector_out(d, to, full);
    }

    fn vector_shift(&mut self, w: u32) {
        let Names { d, m, full, .. } = names(w);
        let (is_long, unsigned) = (bit(w, 7), if bit(w, 24) { U } else { 0 });
        let amount = (is_long as u32) << 22 | bits(w, 16, 6) << 16;
        let op = bits(w, 8, 4);
        let base = 0x0f00_0400 | unsigned | amount;
        match op {
            // To half the size.
            8 | 9 => {
                let op = 0x10 | (op & 1) << 1 | full as u32;
                self.w(two(base | op << 11, OUT, m / 2));
                self.vector_out(d, OUT, false);
            }
            // To twice the size.
            10 => {
                let m = self.vector_in(F0, m, false);
                self.w(two(base | 0x14 << 11, d / 2, m));
            }
            0..=7 | 14 | 15 => {
                let (number, reads) = match op {
                    0..=3 => (op * 2, op & 1 != 0),
                    4 => (8, true),
                    5 => (10, unsigned != 0),
                    6 => (12, false),
                    7 => (14, false),
                    14 => (28, false),
                    _ => (31, false),
                };
                let to = self.target(d, full);
                if reads && !full {
                    self.vector_copy(OUT, d, false);
                }
                let from = self.vector_in(F0, m, full);
                self.w(two(base | number << 11 | full_bit(full || is_long), to, from));
                self.vector_out(d, to, full);
            }
            _ => self.undefined(),
        }
    }

    /// Results that are wider than their operands, or the other way around.
    fn three_different(&mut self, w: u32) {
        let Names { d, n, m, .. } = names(w);
        let op = bits(w, 8, 4);
        let word = 0x0e20_0000 | if bit(w, 24) { U } else { 0 } | bits(w, 20, 2) << 22 | op << 12;
        let (wide_first, narrow) = (matches!(op, 1 | 3 | 4 | 6), matches!(op, 4 | 6));
        let n = self.vector_in(F0, n, wide_first);
        let m = self.vector_in(F1, m, narrow);
        if narrow {
            self.w(three(word, OUT, n, m));
            self.vector_out(d, OUT, false);
        } else if op == 15 {
            self.undefined();
        } else {
            self.w(three(word, d / 2, n, m));
        }
    }

    /// One lane of the second operand for all of the first.
    fn by_scalar(&mut self, w: u32) {
        let (op, size) = (bits(w, 8, 4), bits(w, 20, 2));
        let (d, n) = (double(w, 12, 22), double(w, 16, 7));
        let (m, index) = match size {
            1 => (bits(w, 0, 3), bits(w, 5, 1) << 1 | bits(w, 3, 1)),
            2 => (bits(w, 0, 4), bits(w, 5, 1)),
            _ => return self.undefined(),
        };
        // ARM64 counts lanes through all of a Q register.
        let index = index + (m & 1) * if size == 1 { 4 } else { 2 };
        let place = if size == 1 {
            (index >> 2) << 11 | (index >> 1 & 1) << 21 | (index & 1) << 20
        } else {
            (index >> 1) << 11 | (index & 1) << 21
        };
        let base = 0x0f00_0000 | size << 22 | place | (m / 2) << 16;
        let last = bit(w, 24);
        if matches!(op, 2 | 3 | 6 | 7 | 10 | 11) {
            let n = self.vector_in(F0, n, false);
            return self.w(two(base | if last { U } else { 0 } | op << 12, d / 2, n));
        }
        let full = last;
        let base = base | full_bit(full);
        let to = self.target(d, full);
        match op {
            0 | 4 => {
                if !full {
                    self.vector_copy(OUT, d, false);
                }
                let n = self.vector_in(F0, n, full);
                self.w(two(base | U | op << 12, to, n));
            }
            1 | 5 if size == 2 => {
                let n = self.vector_in(F0, n, full);
                self.w(two(base | 9 << 12, F2, n));
                let d = self.vector_in(F0, d, full);
                self.w(three(if op == 5 { 0x0ea0_d400 } else { 0x0e20_d400 } | full_bit(full), to, d, F2));
            }
            8 | 9 | 12 | 13 => {
                let n = self.vector_in(F0, n, full);
                self.w(two(base | op << 12, to, n));
            }
            _ => return self.undefined(),
        }
        self.vector_out(d, to, full);
    }
}
