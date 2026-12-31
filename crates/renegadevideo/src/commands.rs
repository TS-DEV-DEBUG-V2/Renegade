// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/commands.rs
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

//! The lists of commands that go to the parts for films, which are not those of the GPU: each writes registers of the part,
//! and two of these registers are a window to all others.

/// Writes to the registers behind the window, in order.
#[derive(Default)]
pub struct Commands {
    method: u32,
}

const WINDOW_METHOD: u32 = 0x10;
const WINDOW_VALUE: u32 = 0x11;

impl Commands {
    fn write(&mut self, register: u32, value: u32, each: &mut dyn FnMut(u32, u32)) {
        match register {
            WINDOW_METHOD => self.method = value * 4,
            WINDOW_VALUE => each(self.method, value),
            // Syncpoints, which the submission tells about as well.
            _ => {}
        }
    }

    /// Gives every method and its value to `each`.
    pub fn run(&mut self, words: &[u32], mut each: impl FnMut(u32, u32)) {
        const SET_CLASS: u32 = 0;
        const INCREASING: u32 = 1;
        const SAME: u32 = 2;
        const MASK: u32 = 3;
        const IMMEDIATE: u32 = 4;
        let mut words = words.iter().copied();
        while let Some(word) = words.next() {
            let (register, low) = (word >> 16 & 0xfff, word & 0xffff);
            let masked = |mask: u32| (0..16).filter(move |i| mask >> i & 1 != 0).map(move |i| register + i);
            match word >> 28 {
                SET_CLASS => masked(low & 0x3f).for_each(|r| {
                    if let Some(value) = words.next() {
                        self.write(r, value, &mut each);
                    }
                }),
                kind @ (INCREASING | SAME) => (0..low).for_each(|i| {
                    if let Some(value) = words.next() {
                        self.write(if kind == SAME { register } else { register + i }, value, &mut each);
                    }
                }),
                MASK => masked(low).for_each(|r| {
                    if let Some(value) = words.next() {
                        self.write(r, value, &mut each);
                    }
                }),
                IMMEDIATE => self.write(register, low, &mut each),
                // Nothing else is used by programs.
                _ => return,
            }
        }
    }
}

#[test]
fn all_ways_to_write_a_method() {
    let list = [
        // Both registers of the window, one after the other.
        1 << 28 | 0x10 << 16 | 2, 0x100, 7,
        // By a mask, and with a class.
        3 << 28 | 0x10 << 16 | 3, 0x101, 8,
        0x10 << 16 | 0xf0 << 6 | 3, 0x102, 9,
        // The value again, for the same method, and one inside the command.
        2 << 28 | 0x11 << 16 | 2, 10, 11,
        4 << 28 | 0x11 << 16 | 12,
        // Cut off.
        1 << 28 | 0x10 << 16 | 2, 0x103,
    ];
    let mut seen = Vec::new();
    Commands::default().run(&list, |method, value| seen.push((method, value)));
    assert_eq!(seen, [(0x400, 7), (0x404, 8), (0x408, 9), (0x408, 10), (0x408, 11), (0x408, 12)]);
}
