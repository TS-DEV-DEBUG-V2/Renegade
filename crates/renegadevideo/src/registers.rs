// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/registers.rs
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

//! The registers of a part of the chip. Work starts when a certain one is written.

pub struct Registers([u32; COUNT]);

const COUNT: usize = 0x800 / 4;
/// The one that starts work.
const EXECUTE: u32 = 0x300;

impl Default for Registers {
    fn default() -> Registers {
        Registers([0; COUNT])
    }
}

impl Registers {
    /// Returns whether this starts something.
    pub fn write(&mut self, method: u32, value: u32) -> bool {
        if let Some(register) = self.0.get_mut(method as usize / 4) {
            *register = value;
        }
        method == EXECUTE
    }

    pub fn get(&self, method: u32) -> u32 {
        self.0.get(method as usize / 4).copied().unwrap_or(0)
    }

    /// Addresses are kept without their lowest 8 bits.
    pub fn address(&self, method: u32) -> u64 {
        (self.get(method) as u64) << 8
    }
}
