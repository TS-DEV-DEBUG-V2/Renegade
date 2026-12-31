// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/fields.rs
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

//! Values in structures that programs leave in memory. What is outside of one is zero.

pub struct Fields<'a>(pub &'a [u8]);

impl Fields<'_> {
    pub fn u8(&self, at: usize) -> u8 {
        self.0.get(at).copied().unwrap_or(0)
    }

    pub fn i8(&self, at: usize) -> i8 {
        self.u8(at) as i8
    }

    pub fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.u8(at), self.u8(at + 1)])
    }

    pub fn i16(&self, at: usize) -> i16 {
        self.u16(at) as i16
    }

    pub fn u32(&self, at: usize) -> u32 {
        self.u16(at) as u32 | (self.u16(at + 2) as u32) << 16
    }

    pub fn u64(&self, at: usize) -> u64 {
        self.u32(at) as u64 | (self.u32(at + 4) as u64) << 32
    }

    pub fn array<const N: usize>(&self, at: usize) -> [u8; N] {
        std::array::from_fn(|i| self.u8(at + i))
    }

    /// Splits the 32 bits at a place into parts, from the lowest bit on.
    pub fn parts(&self, at: usize) -> Parts {
        Parts(self.u32(at) as u64)
    }

    pub fn long_parts(&self, at: usize) -> Parts {
        Parts(self.u64(at))
    }
}

pub struct Parts(u64);

impl Parts {
    pub fn next(&mut self, bits: u32) -> u32 {
        let value = self.0 & ((1 << bits) - 1);
        self.0 >>= bits;
        value as u32
    }

    pub fn flag(&mut self) -> bool {
        self.next(1) != 0
    }

    pub fn signed(&mut self, bits: u32) -> i32 {
        let value = self.next(bits) as i32;
        value << (32 - bits) >> (32 - bits)
    }
}

#[test]
fn parts_come_from_the_lowest_bit() {
    let mut parts = Fields(&[0b1010_1101, 0xff]).parts(0);
    assert_eq!((parts.flag(), parts.next(3), parts.signed(4), parts.signed(8), parts.next(16)), (true, 6, -6, -1, 0));
}
