// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/multiply.rs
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


//! Products and quotients.

use super::op::{Halves, Op};
use super::translate::{Builder, T0, T1, T2, T3};
use super::words::{self, Bits, ZR};
use crate::decode::Shift;

impl Builder {
    /// Half of a register, with its sign.
    fn half(&mut self, rd: u8, rn: u8, top: bool) {
        self.w(words::take(false, true, rd, rn, if top { 16 } else { 0 }, 16));
    }

    /// 64 bits from two registers.
    fn join(&mut self, rd: u8, lo: u8, hi: u8) {
        self.w(words::logic(true, Bits::Orr, false, rd, lo, hi, Shift::Lsl, 32));
    }

    /// Two registers from 64 bits.
    fn split(&mut self, lo: u8, hi: u8, from: u8) {
        self.w(words::mov(lo, from));
        self.w(words::shift_right(true, false, hi, from, 32));
    }

    /// Both products of halves, in `T0` and `T1`.
    fn two_products(&mut self, rn: u8, rm: u8, swap: bool) {
        self.half(T0, rn, false);
        self.half(T1, rm, swap);
        self.w(words::mul_add(false, T2, T0, T1, ZR));
        self.half(T0, rn, true);
        self.half(T1, rm, !swap);
        self.w(words::mul_add(false, T1, T0, T1, ZR));
        self.w(words::mov(T0, T2));
    }

    pub(super) fn multiply(&mut self, op: Op) -> bool {
        match op {
            Op::Mul { set, sub, rd, rn, rm, ra } => {
                self.w(words::mul_add(sub, rd, rn, rm, ra.unwrap_or(ZR)));
                if set {
                    self.flags_for(rd, false, false, 0);
                }
            }
            Op::MulLong { signed, set, add, lo, hi, rn, rm } => {
                let more = if add {
                    self.join(T1, lo, hi);
                    T1
                } else {
                    ZR
                };
                self.w(words::mul_add_long(signed, false, T0, rn, rm, more));
                self.split(lo, hi, T0);
                if set {
                    self.flags_for(T0, true, false, 0);
                }
            }
            Op::MulAddBoth { lo, hi, rn, rm } => {
                self.w(words::mul_add_long(false, false, T0, rn, rm, lo));
                self.w(words::add(true, false, false, T0, T0, hi, Shift::Lsl, 0));
                self.split(lo, hi, T0);
            }
            Op::MulHalves { rd, rn, rm, ra, halves: Halves { n, m } } => {
                self.half(T0, rn, n);
                self.half(T1, rm, m);
                self.w(words::mul_add(false, rd, T0, T1, ra.unwrap_or(ZR)));
            }
            Op::MulWordHalf { rd, rn, rm, ra, top } => {
                self.half(T1, rm, top);
                self.w(words::mul_add_long(true, false, T0, rn, T1, ZR));
                self.w(words::shift_right(true, false, T0, T0, 16));
                self.w(words::add(false, false, false, rd, T0, ra.unwrap_or(ZR), Shift::Lsl, 0));
            }
            Op::MulHalvesLong { lo, hi, rn, rm, halves: Halves { n, m } } => {
                self.half(T0, rn, n);
                self.half(T1, rm, m);
                self.join(T2, lo, hi);
                self.w(words::mul_add_long(true, false, T0, T0, T1, T2));
                self.split(lo, hi, T0);
            }
            Op::MulDual { rd, rn, rm, ra, swap, sub } => {
                self.two_products(rn, rm, swap);
                self.w(words::add(false, sub, false, T0, T0, T1, Shift::Lsl, 0));
                self.w(words::add(false, false, false, rd, T0, ra.unwrap_or(ZR), Shift::Lsl, 0));
            }
            Op::MulDualLong { lo, hi, rn, rm, swap, sub } => {
                self.two_products(rn, rm, swap);
                self.join(T2, lo, hi);
                for (product, sub) in [(T0, false), (T1, sub)] {
                    self.w(words::take(true, true, T3, product, 0, 32));
                    self.w(words::add(true, sub, false, T2, T2, T3, Shift::Lsl, 0));
                }
                self.split(lo, hi, T2);
            }
            Op::MulTop { rd, rn, rm, ra, round, sub } => {
                let more = match ra {
                    Some(ra) => {
                        self.w(words::shift_left(true, T1, ra, 32));
                        T1
                    }
                    None => ZR,
                };
                self.w(words::mul_add_long(true, sub, T0, rn, rm, more));
                if round {
                    self.w(words::movz(T1, 0x8000, true));
                    self.w(words::add(true, false, false, T0, T0, T1, Shift::Lsl, 0));
                }
                self.w(words::shift_right(true, false, rd, T0, 32));
            }
            Op::Divide { signed, rd, rn, rm } => self.w(words::divide(signed, rd, rn, rm)),
            _ => return false,
        }
        true
    }
}
