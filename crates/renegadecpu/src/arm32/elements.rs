// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/elements.rs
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


//! Vector loads and stores, which can take structures apart.

use super::arm::{bit, bits, reg};
use super::transfer::{copy_lane, double, get_lane, set_lane};
use super::translate::{Builder, T1};
use super::words::{self, Index, Way};
use crate::decode::Shift;

/// Four registers in a row.
const PARTS: u8 = 24;

impl Builder {
    pub(super) fn elements(&mut self, w: u32) {
        let (load, rn, rm) = (bit(w, 21), reg(w, 16), reg(w, 0));
        let d = double(w, 12, 22);
        let what = bits(w, 8, 4);
        if rn == 15 {
            return self.undefined();
        }
        let bytes = if bit(w, 23) {
            if what >> 2 == 3 { self.repeat(w, load, d, rn) } else { self.one_lane(w, load, d, rn) }
        } else {
            self.whole_registers(load, d, rn, what, bits(w, 6, 2))
        };
        let Some(bytes) = bytes else { return self.undefined() };
        match rm {
            15 => {}
            13 => self.add_const(rn, rn, bytes),
            _ => self.w(words::add(false, false, false, rn, rn, rm, Shift::Lsl, 0)),
        }
    }

    /// Returns how many bytes there are, or `None` if there is no such instruction.
    fn whole_registers(&mut self, load: bool, d: u8, rn: u8, what: u32, size: u32) -> Option<u32> {
        // Registers of a structure, how far they are from each other, and how many structures follow each other.
        let (parts, step, times) = match what {
            7 => (1, 1, 1),
            10 => (1, 1, 2),
            6 => (1, 1, 3),
            2 => (1, 1, 4),
            8 => (2, 1, 1),
            9 => (2, 2, 1),
            3 => (2, 2, 2),
            4 => (3, 1, 1),
            5 => (3, 2, 1),
            0 => (4, 1, 1),
            1 => (4, 2, 1),
            _ => return None,
        };
        let bytes = parts as u32 * times as u32 * 8;
        if d as u32 + (parts as u32 - 1) * step + times as u32 > 32 {
            return None;
        }
        let access = (load as u32) << 22 | (rn as u32) << 5;
        if parts == 1 {
            let mut i = 0;
            while i < times {
                let r = d + i;
                let way = if load { Way::Load } else { Way::Store };
                if r % 2 == 0 && i + 1 < times {
                    self.w(words::memory(true, 4, way, r / 2, rn, i as i32 * 8, Index::Offset)?);
                    i += 2;
                    continue;
                }
                if !load {
                    self.vector_copy(PARTS, r, false);
                }
                self.w(words::memory(true, 3, way, PARTS, rn, i as i32 * 8, Index::Offset)?);
                if load {
                    self.vector_out(r, PARTS, false);
                }
                i += 1;
            }
            return Some(bytes);
        }
        // With two times, both halves of the registers are used.
        let word = 0x0c00_0000 | access | (times as u32 - 1) << 30 | size << 10 | PARTS as u32;
        let word = word | [8, 4, 0][parts as usize - 2] << 12;
        let lanes = (0..parts).flat_map(|part| (0..times).map(move |half| (part, half)));
        if load {
            self.w(word);
        }
        for (part, half) in lanes {
            let r = d + part * step as u8 + half;
            self.w(if load {
                copy_lane(3, r / 2, r % 2, PARTS + part, half)
            } else {
                copy_lane(3, PARTS + part, half, r / 2, r % 2)
            });
        }
        if !load {
            self.w(word);
        }
        Some(bytes)
    }

    /// One lane of each register.
    fn one_lane(&mut self, w: u32, load: bool, d: u8, rn: u8) -> Option<u32> {
        let (size, count) = (bits(w, 10, 2) as u8, bits(w, 8, 2) as u8 + 1);
        let more = bits(w, 4, 4) as u8;
        let index = more >> (size + 1);
        let step = match size {
            0 => 1,
            1 => 1 + (more >> 1 & 1),
            _ => 1 + (more >> 2 & 1),
        };
        if d + (count - 1) * step >= 32 {
            return None;
        }
        for i in 0..count {
            let r = d + i * step;
            let lane = index + (r % 2) * (8 >> size);
            let way = if load { Way::Load } else { Way::Store };
            let transfer = words::memory(false, size, way, T1, rn, (i as i32) << size, Index::Offset)?;
            if load {
                self.w(transfer);
                self.w(set_lane(size, r / 2, lane, T1));
            } else {
                self.w(get_lane(size, false, T1, r / 2, lane));
                self.w(transfer);
            }
        }
        Some((count as u32) << size)
    }

    /// One element for all lanes of each register.
    fn repeat(&mut self, w: u32, load: bool, d: u8, rn: u8) -> Option<u32> {
        let (size, count) = (bits(w, 6, 2).min(2) as u8, bits(w, 8, 2) as u8 + 1);
        let far = bit(w, 5);
        let step = 1 + far as u8;
        if !load || d + (count - 1) * step + (count == 1 && far) as u8 >= 32 {
            return None;
        }
        for i in 0..count {
            let r = d + i * step;
            self.w(words::memory(false, size, Way::Load, T1, rn, (i as i32) << size, Index::Offset)?);
            self.w(0x0e00_0c00 | 1 << size << 16 | (T1 as u32) << 5 | PARTS as u32);
            self.vector_out(r, PARTS, false);
            if count == 1 && far {
                self.vector_out(r + 1, PARTS, false);
            }
        }
        Some((count as u32) << size)
    }
}
