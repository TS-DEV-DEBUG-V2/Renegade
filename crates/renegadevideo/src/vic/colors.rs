// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/vic/colors.rs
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

//! Lines of colors, and how brightness and two differences become red, green and blue. Everything has 10 bits here.

use crate::fields::Fields;

/// The three colors of a line and what covers something. Each is on its own, so that many can be worked on at once.
#[derive(Default)]
pub struct Row(pub [Vec<i32>; 4]);

const MOST: i32 = 1023;

impl Row {
    pub fn width(&self) -> usize {
        self.0[0].len()
    }

    pub fn resize(&mut self, width: usize) {
        self.0.iter_mut().for_each(|c| c.resize(width, 0));
    }

    /// Alpha comes first in `color`.
    pub fn fill(&mut self, color: [i32; 4]) {
        let [alpha, red, green, blue] = color;
        self.0.iter_mut().zip([red, green, blue, alpha]).for_each(|(c, v)| c.fill(v));
    }

    /// Puts another line on top.
    pub fn put(&mut self, at: usize, other: &Row) {
        self.0.iter_mut().zip(&other.0).for_each(|(to, from)| to[at..at + from.len()].copy_from_slice(from));
    }
}

/// What each color gets of the three that come in, and what is added. All are 256 times as large as they are meant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    /// A row for each color that comes out.
    rows: [[i32; 4]; 3],
    shift: u32,
}

/// `None` changes nothing.
pub type Change = Option<Matrix>;

impl Matrix {
    /// For high definition, where brightness is from 16 to 235 of 255, as nearly all films have it.
    const TO_RGB: Matrix = Matrix {
        rows: [
            [298, 0, 459, -(298 * 64 + 459 * 512)],
            [298, -55, -136, -(298 * 64) + (55 + 136) * 512],
            [298, 541, 0, -(298 * 64 + 541 * 512)],
        ],
        shift: 0,
    };
    const TO_YUV: Matrix =
        Matrix { rows: [[47, 157, 16, 64 * 256], [-26, -87, 112, 512 * 256], [112, -102, -10, 512 * 256]], shift: 0 };
    const SAME: Matrix = Matrix { rows: [[256, 0, 0, 0], [0, 256, 0, 0], [0, 0, 256, 0]], shift: 0 };

    /// The usual one if a program gives none.
    pub fn between(from_yuv: bool, to_yuv: bool) -> Matrix {
        match (from_yuv, to_yuv) {
            (true, false) => Matrix::TO_RGB,
            (false, true) => Matrix::TO_YUV,
            _ => Matrix::SAME,
        }
    }

    /// Its columns come one after the other, each in 64 bits.
    pub fn read(fields: &Fields, at: usize) -> Change {
        let mut matrix = Matrix { rows: [[0; 4]; 3], shift: 0 };
        let mut is_on = false;
        for column in 0..4 {
            let mut parts = fields.long_parts(at + column * 8);
            matrix.rows.iter_mut().for_each(|r| r[column] = parts.signed(20));
            match column {
                0 => matrix.shift = parts.next(4),
                1 => is_on = parts.next(4) >> 3 != 0,
                _ => {}
            }
        }
        is_on.then_some(matrix)
    }

    #[inline(always)]
    pub fn apply(&self, row: &mut Row) {
        if *self == Matrix::SAME {
            return;
        }
        /// Added to a small number, it leaves that in the lowest bits. This is quicker than to convert it.
        const TO_BITS: f32 = (1 << 23) as f32;
        const ONE: f32 = 256.0;
        // Processors multiply these much quicker than whole numbers, and 24 bits are enough.
        let scale = 1.0 / (ONE * (1u32 << self.shift) as f32);
        let rows = self.rows.map(|r| [r[0] as f32 * scale, r[1] as f32 * scale, r[2] as f32 * scale, r[3] as f32 / ONE]);
        let [a, b, c, _] = &mut row.0;
        for ((a, b), c) in a.iter_mut().zip(b).zip(c) {
            let (x, y, z) = (*a as f32, *b as f32, *c as f32);
            let one = |r: [f32; 4]| {
                let sum = r[0] * x + r[1] * y + r[2] * z + r[3];
                (sum.max(0.0).min(MOST as f32) + TO_BITS).to_bits() as i32 & MOST
            };
            (*a, *b, *c) = (one(rows[0]), one(rows[1]), one(rows[2]));
        }
    }
}

#[test]
fn films_get_their_colors() {
    let mut row = Row([vec![64, 940, 502, 252], vec![512, 512, 512, 408], vec![512, 512, 512, 960], vec![0; 4]]);
    Matrix::between(true, false).apply(&mut row);
    let near = |i: usize, want: [i32; 3]| (0..3).all(|c| (row.0[c][i] - want[c]).abs() < 12);
    assert!(near(0, [0; 3]) && near(1, [1019; 3]) && near(2, [510; 3]) && near(3, [1019, 0, 0]), "{:?}", row.0);
    let mut row = Row([vec![1023], vec![0], vec![0], vec![0]]);
    Matrix::between(false, true).apply(&mut row);
    assert!((row.0[0][0] - 252).abs() < 8 && (row.0[2][0] - 960).abs() < 8, "{:?}", row.0);
}

#[test]
fn a_matrix_of_a_program() {
    let mut data = vec![0; 32];
    // Swaps the first two, which get half as large, and adds 1 to the last.
    data[..8].copy_from_slice(&(256u64 << 20 | 1 << 60).to_le_bytes());
    data[8..16].copy_from_slice(&(256u64 | 1 << 63).to_le_bytes());
    data[16..24].copy_from_slice(&(512u64 << 40).to_le_bytes());
    data[24..32].copy_from_slice(&(256u64 << 40).to_le_bytes());
    let mut row = Row([vec![100], vec![200], vec![300], vec![7]]);
    Matrix::read(&Fields(&data), 0).unwrap().apply(&mut row);
    assert_eq!(row.0.map(|c| c[0]), [100, 50, 301, 7]);
    data[15] = 0;
    assert_eq!(Matrix::read(&Fields(&data), 0), None);
}
