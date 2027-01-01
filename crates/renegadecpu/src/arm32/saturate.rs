// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/saturate.rs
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


//! Results that stop at the largest and the smallest number.

use super::op::Op;
use super::translate::{Builder, T0, T1, T2, T3};
use super::words;
use crate::decode::Shift;

const GREATER_OR_EQUAL: u8 = 10;
const LESS_OR_EQUAL: u8 = 13;
const EQUAL: u8 = 0;

impl Builder {
    /// Brings a number with a sign into the range of `bits` bits. Changes the flags, and `T2`.
    pub(super) fn limit(&mut self, reg: u8, signed: bool, bits: u8) {
        if signed && bits >= 32 {
            return;
        }
        let top = (1u64 << (bits - signed as u8)) as u32 - 1;
        for (limit, cond) in [(top, LESS_OR_EQUAL), (if signed { !top } else { 0 }, GREATER_OR_EQUAL)] {
            self.constant(T2, limit);
            self.w(words::add(false, true, true, words::ZR, reg, T2, Shift::Lsl, 0));
            self.w(words::select(reg, reg, T2, cond));
        }
    }

    pub(super) fn saturate(&mut self, op: Op) {
        match op {
            Op::Saturate { signed, rd, rn, bits, by } => {
                let from = self.shifted(T0, rn, by);
                if from != T0 {
                    self.w(words::mov(T0, from));
                }
                self.keeping_flags(|b| b.limit(T0, signed, bits));
                self.w(words::mov(rd, T0));
            }
            Op::SaturateTwo { signed, rd, rn, bits } => {
                self.w(words::take(false, true, T0, rn, 0, 16));
                self.w(words::take(false, true, T1, rn, 16, 16));
                self.keeping_flags(|b| {
                    b.limit(T0, signed, bits);
                    b.limit(T1, signed, bits);
                });
                self.w(words::insert(false, T0, T1, 16, 16));
                self.w(words::mov(rd, T0));
            }
            Op::AddSaturated { rd, rn, rm, double, sub } => {
                self.w(words::take(true, true, T0, rn, 0, 32));
                self.w(words::take(true, true, T1, rm, 0, 32));
                self.keeping_flags(|b| {
                    if double {
                        b.w(words::add(true, false, false, T1, T1, T1, Shift::Lsl, 0));
                        b.limit_wide(T1);
                    }
                    b.w(words::add(true, sub, false, T0, T0, T1, Shift::Lsl, 0));
                    b.limit_wide(T0);
                });
                self.w(words::mov(rd, T0));
            }
            _ => unreachable!(),
        }
    }

    /// Brings 64 bits into the range of 32, and leaves the sign in the upper half.
    fn limit_wide(&mut self, reg: u8) {
        self.w(words::take(true, true, T3, reg, 0, 32));
        self.w(words::shift_right(true, true, T2, reg, 63));
        // The largest number, or its opposite for negative ones.
        self.w(words::logic_imm(words::Bits::Eor, T2, T2, 0x7fff_ffff).unwrap());
        self.w(words::take(true, true, T2, T2, 0, 32));
        self.w(words::add(true, true, true, words::ZR, reg, T3, Shift::Lsl, 0));
        self.w(words::select(reg, T3, T2, EQUAL) | 1 << 31);
    }
}
