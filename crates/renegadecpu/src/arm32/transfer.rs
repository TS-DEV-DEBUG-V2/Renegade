// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/transfer.rs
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


//! Floating point registers: where ARM64 has them, and how they get to memory and to the other registers.
//!
//! S and D registers are parts of Q registers here, while ARM64 has each of them in a register of its own.

use super::arm::{bit, bits, reg};
use super::translate::{Builder, T0, T1};
use super::words::{self, Bits, Index, Way};
use crate::decode::Shift;
use crate::interp::{FPCR, FPSR, NZCV};

/// Free vector registers.
pub(super) const F0: u8 = 16;
pub(super) const F1: u8 = 17;
pub(super) const F2: u8 = 18;
/// Results, before they go where they belong.
pub(super) const OUT: u8 = 20;
pub(super) const OUT2: u8 = 21;
/// The flags of the last comparison, as `FPSCR` has them.
pub(super) const STATUS: u8 = 15;

/// Number of an S register from its two places.
pub(super) fn single(w: u32, at: u32, low: u32) -> u8 {
    (bits(w, at, 4) << 1 | bits(w, low, 1)) as u8
}

/// Number of a D register from its two places.
pub(super) fn double(w: u32, at: u32, high: u32) -> u8 {
    (bits(w, high, 1) << 4 | bits(w, at, 4)) as u8
}

/// How ARM64 names a lane: the lowest set bit says the size.
pub(super) fn lane(size: u8, index: u8) -> u32 {
    ((index as u32) << 1 | 1) << size
}

/// Copies a lane to another one. Everything else in `rd` stays.
pub(super) fn copy_lane(size: u8, rd: u8, to: u8, rn: u8, from: u8) -> u32 {
    0x6e00_0400 | lane(size, to) << 16 | (from as u32) << size << 11 | (rn as u32) << 5 | rd as u32
}

/// Puts a usual register into a lane.
pub(super) fn set_lane(size: u8, rd: u8, to: u8, rn: u8) -> u32 {
    0x4e00_1c00 | lane(size, to) << 16 | (rn as u32) << 5 | rd as u32
}

/// Takes a lane of up to 32 bits into a usual register.
pub(super) fn get_lane(size: u8, signed: bool, rd: u8, rn: u8, from: u8) -> u32 {
    (if signed { 0x0e00_2c00 } else { 0x0e00_3c00 }) | lane(size, from) << 16 | (rn as u32) << 5 | rd as u32
}

fn whole(rd: u8, rn: u8) -> u32 {
    0x4ea0_1c00 | (rn as u32) << 16 | (rn as u32) << 5 | rd as u32
}

impl Builder {
    /// A register whose lowest lane is this S or D register.
    pub(super) fn real_in(&mut self, temp: u8, r: u8, is_double: bool) -> u8 {
        let (size, lanes) = if is_double { (3, 2) } else { (2, 4) };
        if r % lanes == 0 {
            return r / lanes;
        }
        self.w(copy_lane(size, temp, 0, r / lanes, r % lanes));
        temp
    }

    /// Puts the lowest lane of `from` into this S or D register.
    pub(super) fn real_out(&mut self, r: u8, from: u8, is_double: bool) {
        let (size, lanes) = if is_double { (3, 2) } else { (2, 4) };
        self.w(copy_lane(size, r / lanes, r % lanes, from, 0));
    }

    /// A register with this D register in its lower half, or the whole Q register that starts there.
    pub(super) fn vector_in(&mut self, temp: u8, d: u8, full: bool) -> u8 {
        if full { d / 2 } else { self.real_in(temp, d, true) }
    }

    /// The same as `vector_in`, but always a copy.
    pub(super) fn vector_copy(&mut self, temp: u8, d: u8, full: bool) {
        let from = self.vector_in(temp, d, full);
        if from != temp {
            self.w(whole(temp, from));
        }
    }

    pub(super) fn vector_out(&mut self, d: u8, from: u8, full: bool) {
        if !full {
            self.real_out(d, from, true);
        } else if d / 2 != from {
            self.w(whole(d / 2, from));
        }
    }

    /// Where a result can go at once, if there is such a place.
    pub(super) fn target(&self, d: u8, full: bool) -> u8 {
        if full { d / 2 } else { OUT }
    }

    /// Between floating point registers and memory or two usual registers.
    pub(super) fn real_memory(&mut self, w: u32) {
        let is_double = bit(w, 8);
        let first = if is_double { double(w, 12, 22) } else { single(w, 12, 22) };
        let (load, rn) = (bit(w, 20), reg(w, 16));
        if bits(w, 21, 7) == 0b110_0010 {
            // Two usual registers at once.
            let (rt, rt2) = (reg(w, 12), reg(w, 16));
            if !is_double {
                for (r, s) in [(rt, single(w, 0, 5)), (rt2, single(w, 0, 5) + 1)] {
                    if s < 32 {
                        self.w(if load { get_lane(2, false, r, s / 4, s % 4) } else { set_lane(2, s / 4, s % 4, r) });
                    }
                }
                return;
            }
            let d = double(w, 0, 5);
            if load {
                // UMOV of 64 bits.
                self.w(0x4e00_3c00 | lane(3, d % 2) << 16 | (d as u32 / 2) << 5 | T0 as u32);
                self.w(words::mov(rt, T0));
                self.w(words::shift_right(true, false, rt2, T0, 32));
            } else {
                self.w(words::logic(true, Bits::Orr, false, T0, rt, rt2, Shift::Lsl, 32));
                self.w(set_lane(3, d / 2, d % 2, T0));
            }
            return;
        }
        let (before, up, back) = (bit(w, 24), bit(w, 23), bit(w, 21));
        let bytes = bits(w, 0, 8) as i32 * 4;
        if before && !back {
            let base = self.base(rn);
            return self.real_block(load, is_double, first, 1, base, if up { bytes } else { -bytes });
        }
        if !before && !up {
            return self.undefined();
        }
        let base = self.base(rn);
        let count = (bits(w, 0, 8) >> is_double as u32) as u8;
        self.real_block(load, is_double, first, count, base, if before { -bytes } else { 0 });
        if back {
            self.add_const(rn, rn, if up { bytes } else { -bytes } as u32);
        }
    }

    /// Several registers in a row, in as few transfers as there can be.
    fn real_block(&mut self, load: bool, is_double: bool, first: u8, count: u8, mut base: u8, mut offset: i32) {
        let (size, lanes) = if is_double { (3u8, 2) } else { (2, 4) };
        let way = if load { Way::Load } else { Way::Store };
        let last = offset + ((count as i32) << size);
        if !(-256..4096).contains(&offset) || last > 4096 {
            self.add_const(T0, base, offset as u32);
            (base, offset) = (T0, 0);
        }
        let (mut r, mut left) = (first, count);
        while left > 0 && r < 32 {
            if r % lanes == 0 && left >= lanes {
                match words::memory(true, 4, way, r / lanes, base, offset, Index::Offset) {
                    Some(word) => self.w(word),
                    None => {
                        self.add_const(T1, base, offset as u32);
                        self.w(words::memory(true, 4, way, r / lanes, T1, 0, Index::Offset).unwrap());
                    }
                }
                (r, left, offset) = (r + lanes, left - lanes, offset + 16);
                continue;
            }
            // Loads into a register clear the rest of it, so they go another way.
            let from = if load { OUT } else { self.real_in(F0, r, is_double) };
            match words::memory(true, size, way, from, base, offset, Index::Offset) {
                Some(word) => self.w(word),
                None => {
                    self.add_const(T1, base, offset as u32);
                    self.w(words::memory(true, size, way, from, T1, 0, Index::Offset).unwrap());
                }
            }
            if load {
                self.real_out(r, OUT, is_double);
            }
            (r, left, offset) = (r + 1, left - 1, offset + (1 << size));
        }
    }

    /// Between one usual register and floating point ones.
    pub(super) fn real_transfer(&mut self, w: u32) {
        let (load, rt) = (bit(w, 20), reg(w, 12));
        let what = bits(w, 21, 3);
        if !bit(w, 8) {
            return match what {
                0 => {
                    let s = single(w, 16, 7);
                    self.w(if load { get_lane(2, false, rt, s / 4, s % 4) } else { set_lane(2, s / 4, s % 4, rt) });
                }
                7 => self.real_status(load, rt, reg(w, 16)),
                _ => self.undefined(),
            };
        }
        let d = double(w, 16, 7);
        let (high, low) = (bits(w, 21, 2), bits(w, 5, 2));
        if !load && bit(w, 23) {
            // VDUP, where these bits are the size.
            let size = match (bit(w, 22), bit(w, 5)) {
                (false, false) => 2,
                (false, true) => 1,
                (true, false) => 0,
                _ => return self.undefined(),
            };
            let full = bit(w, 21);
            let to = self.target(d, full);
            self.w(0x0e00_0c00 | (full as u32) << 30 | lane(size, 0) << 16 | (rt as u32) << 5 | to as u32);
            return self.vector_out(d, to, full);
        }
        let (size, index) = if high & 2 != 0 {
            (0, (high & 1) << 2 | low)
        } else if low & 1 != 0 {
            (1, (high & 1) << 1 | low >> 1)
        } else {
            (2, high & 1)
        };
        let index = index as u8 + (d % 2) * (8 >> size);
        if load {
            self.w(get_lane(size, size < 2 && !bit(w, 23), rt, d / 2, index));
        } else {
            self.w(set_lane(size, d / 2, index, rt));
        }
    }

    /// VMRS and VMSR.
    fn real_status(&mut self, load: bool, rt: u8, which: u8) {
        const FLAGS: u32 = 0xf000_0000;
        /// Rounding and the like.
        const SETTINGS: u32 = 0x07f0_0000;
        const NOTES: u32 = 0x0800_009f;
        match (load, which) {
            (true, 1) if rt == 15 => {
                if !std::mem::take(&mut self.compared) {
                    self.w(words::write_system(NZCV, STATUS));
                }
            }
            (true, 1) => {
                self.w(words::read_system(T0, FPCR));
                self.w(words::read_system(T1, FPSR));
                self.w(words::logic(false, Bits::Orr, false, T0, T0, T1, Shift::Lsl, 0));
                self.w(words::logic(false, Bits::Orr, false, rt, T0, STATUS, Shift::Lsl, 0));
            }
            (false, 1) => {
                self.w(words::logic_imm(Bits::And, STATUS, rt, FLAGS).unwrap());
                self.constant(T1, NOTES);
                self.w(words::logic(false, Bits::And, false, T1, rt, T1, Shift::Lsl, 0));
                self.w(words::write_system(FPSR, T1));
                self.w(words::logic_imm(Bits::And, T0, rt, SETTINGS).unwrap());
                self.w(words::write_system(FPCR, T0));
            }
            // What the processor can do: FPSID, MVFR2, MVFR1 and MVFR0 of a Cortex-A57.
            (true, 0) => self.constant(rt, 0x4103_4070),
            (true, 5) => self.constant(rt, 0x43),
            (true, 6) => self.constant(rt, 0x1211_1111),
            (true, 7) => self.constant(rt, 0x1011_0222),
            _ => self.undefined(),
        }
    }
}
