// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/memory.rs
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


//! Loads and stores of the usual registers.
//!
//! Addresses have 32 bits. Sums with registers are done in 32 bits before, as guests like to add negative numbers.

use super::op::{By, Offset, Op};
use super::translate::{Builder, T0, T1, T2};
use super::words::{self, Bits, Index, Way};
use crate::decode::Shift;

const PC: u8 = 15;

impl Builder {
    /// The base of an address. The program counter is rounded down to four bytes.
    pub(super) fn base(&mut self, rn: u8) -> u8 {
        if rn != PC {
            return rn;
        }
        let here = self.here() & !3;
        self.constant(T0, here);
        T0
    }

    /// `rn` with the offset.
    fn moved(&mut self, rd: u8, rn: u8, offset: Offset) {
        match offset {
            Offset::Imm(v) => self.add_const(rd, rn, v as u32),
            Offset::Reg { rm, sub, by: By::Amount(kind, n) } if n < 32 && kind != Shift::Ror => {
                self.w(words::add(false, sub, false, rd, rn, rm, kind, n));
            }
            Offset::Reg { rm, sub, by } => {
                let rm = self.shifted(T2, rm, by);
                self.w(words::add(false, sub, false, rd, rn, rm, Shift::Lsl, 0));
            }
        }
    }

    /// Where a transfer goes. What `rn` becomes afterwards is left to `write_back`.
    fn address(&mut self, rn: u8, offset: Offset, index: Index) -> (u8, i32) {
        let base = self.base(rn);
        match (index, offset) {
            (Index::After, _) => (base, 0),
            (Index::Offset, Offset::Imm(v)) if (-256..256).contains(&v) || (0..4096).contains(&v) => (base, v),
            _ => {
                self.moved(T0, base, offset);
                (T0, 0)
            }
        }
    }

    /// Whether a load changes the register that its own base moves by afterwards. The old value counts, so the new base is
    /// made before, in T0.
    fn is_early(&mut self, rn: u8, offset: Offset, index: Index, loads: &[u8]) -> bool {
        let is_early = index == Index::After && matches!(offset, Offset::Reg { rm, .. } if loads.contains(&rm));
        if is_early {
            self.moved(T0, rn, offset);
        }
        is_early
    }

    fn write_back(&mut self, rn: u8, offset: Offset, index: Index, is_early: bool) {
        match index {
            Index::After if is_early => self.w(words::mov(rn, T0)),
            Index::Offset => {}
            Index::Before => self.w(words::mov(rn, T0)),
            Index::After => self.moved(rn, rn, offset),
        }
    }

    /// A transfer with an offset that may not fit.
    fn transfer(&mut self, way: Way, size: u8, rt: u8, rn: u8, offset: i32) {
        match words::memory(false, size, way, rt, rn, offset, Index::Offset) {
            Some(word) => self.w(word),
            None => {
                self.add_const(T0, rn, offset as u32);
                self.w(words::memory(false, size, way, rt, T0, 0, Index::Offset).unwrap());
            }
        }
    }

    pub(super) fn memory(&mut self, op: Op) {
        match op {
            Op::Memory { way, size, rt, rn, offset, index } => {
                let to = if rt == PC { if way == Way::Store { self.reg(PC) } else { T1 } } else { rt };
                if let (Offset::Imm(v), false) = (offset, rn == PC || index == Index::Offset || rt == rn) {
                    if let Some(word) = words::memory(false, size, way, to, rn, v, index) {
                        self.w(word);
                        if rt == PC && way != Way::Store {
                            self.jump_reg(T1);
                        }
                        return;
                    }
                }
                let (at, more) = self.address(rn, offset, index);
                let is_early = way != Way::Store && self.is_early(rn, offset, index, &[rt]);
                self.transfer(way, size, to, at, more);
                self.write_back(rn, offset, index, is_early);
                if rt == PC && way != Way::Store {
                    self.jump_reg(T1);
                }
            }
            Op::Two { load, rt, rt2, rn, offset, index } => {
                let (at, more) = self.address(rn, offset, index);
                let (at, more) = if words::pair(load, rt, rt2, at, more).is_some() {
                    (at, more)
                } else {
                    self.add_const(T0, at, more as u32);
                    (T0, 0)
                };
                let is_early = load && self.is_early(rn, offset, index, &[rt, rt2]);
                self.w(words::pair(load, rt, rt2, at, more).unwrap());
                self.write_back(rn, offset, index, is_early);
            }
            Op::Many { load, rn, list, start, after } => self.many(load, rn, list, start, after),
            _ => unreachable!(),
        }
    }

    fn many(&mut self, load: bool, rn: u8, list: u16, start: i32, after: Option<i32>) {
        let mut base = self.base(rn);
        if load && list >> rn & 1 != 0 {
            self.w(words::mov(T0, rn));
            base = T0;
        }
        let here = if !load && list >> PC != 0 { self.reg(PC) } else { T1 };
        let list: Vec<u8> = (0..16).filter(|r| list >> r & 1 != 0).map(|r| if r == PC { here } else { r }).collect();
        for (i, two) in list.chunks(2).enumerate() {
            let offset = start + i as i32 * 8;
            match *two {
                [one, other] => self.w(words::pair(load, one, other, base, offset).unwrap()),
                [one] => self.transfer(if load { Way::Load } else { Way::Store }, 2, one, base, offset),
                _ => unreachable!(),
            }
        }
        if let Some(after) = after {
            self.add_const(rn, rn, after as u32);
        }
        if load && list.last() == Some(&T1) {
            self.jump_reg(T1);
        }
    }

    pub(super) fn exclusive(&mut self, op: Op) {
        match op {
            Op::LoadExclusive { size, rt, rt2, rn, offset } => {
                let at = self.exclusive_address(rn, offset);
                if size == 3 {
                    self.w(words::load_exclusive(3, T1, at));
                    self.w(words::mov(rt, T1));
                    self.w(words::shift_right(true, false, rt2, T1, 32));
                } else {
                    self.w(words::load_exclusive(size as u32, rt, at));
                }
            }
            Op::StoreExclusive { size, rd, rt, rt2, rn, offset } => {
                let at = self.exclusive_address(rn, offset);
                if size == 3 {
                    self.w(words::logic(true, Bits::Orr, false, T1, rt, rt2, Shift::Lsl, 32));
                    self.w(words::store_exclusive(3, rd, T1, at));
                } else {
                    self.w(words::store_exclusive(size as u32, rd, rt, at));
                }
            }
            Op::StoreRelease { size, rt, rn } => self.w(words::store_release(size as u32, rt, rn)),
            _ => unreachable!(),
        }
    }

    fn exclusive_address(&mut self, rn: u8, offset: u32) -> u8 {
        if offset == 0 {
            return rn;
        }
        self.add_const(T0, rn, offset);
        T0
    }

    /// Jumps by as many halves as a table says.
    pub(super) fn table(&mut self, half: bool, rn: u8, rm: u8) {
        let here = self.here();
        let rn = self.reg(rn);
        self.w(words::add(false, false, false, T0, rn, rm, Shift::Lsl, half as u8));
        self.w(words::memory(false, half as u8, Way::Load, T0, T0, 0, Index::Offset).unwrap());
        self.constant(T2, here | 1);
        self.w(words::add(false, false, false, T0, T2, T0, Shift::Lsl, 1));
        self.jump_reg(T0);
    }
}

