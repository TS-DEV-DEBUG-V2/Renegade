// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/h265/scaling.rs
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

//! Tables that say how exactly parts of a picture are kept, by how fine they are.

use crate::bits::Bits;
use crate::fields::Fields;
use crate::load;
use crate::nvdec::Work;

const SIZE: usize = 0x3f0;

pub struct Tables(Vec<u8>);

/// The tables, if the film has some.
pub fn read(work: &Work, fields: &Fields, register: u32) -> Option<Tables> {
    let is_used = fields.u32(0x60) >> 6 & 1 != 0;
    is_used.then(|| load(work.memory, work.registers.address(register), SIZE)).flatten().map(Tables)
}

/// The places of a square in the order they are written: along its diagonals, each from the lower left to the upper right.
fn diagonal(side: usize) -> impl Iterator<Item = usize> {
    let line = move |sum: usize| (0..=sum).map(move |x| (x, sum - x)).filter(move |&(x, y)| x < side && y < side);
    (0..2 * side - 1).flat_map(line).map(move |(x, y)| y * side + x)
}

impl Tables {
    pub fn write(&self, bits: &mut Bits) {
        const SIZES: usize = 4;
        /// Where the tables of each size start, and the entries for what is the same all over.
        const STARTS: [usize; SIZES] = [0x10, 0x70, 0x1f0, 0x370];
        const EVEN: [usize; SIZES] = [0, 0, 0, 6];
        let fields = Fields(&self.0);
        for size in 0..SIZES {
            let side = if size == 0 { 4 } else { 8 };
            // The largest size only has one for each way to predict.
            for i in 0..if size == 3 { 2 } else { 6 } {
                bits.flag(true);
                let mut last = 8;
                if size > 1 {
                    last = fields.u8(EVEN[size] + i).max(1);
                    bits.se(last as i32 - 8);
                }
                for place in diagonal(side) {
                    let entry = fields.u8(STARTS[size] + i * side * side + place).max(1);
                    bits.se(entry.wrapping_sub(last) as i8 as i32);
                    last = entry;
                }
            }
        }
    }
}

#[test]
fn diagonals() {
    assert_eq!(diagonal(4).collect::<Vec<_>>(), [0, 4, 1, 8, 5, 2, 12, 9, 6, 3, 13, 10, 7, 14, 11, 15]);
    assert_eq!(diagonal(8).count(), 64);
}
