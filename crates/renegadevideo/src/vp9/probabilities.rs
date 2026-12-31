// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/vp9/probabilities.rs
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

//! The table of probabilities, whose parts are where the hardware can read them quickly.

use rusty_vp9::Probabilities;

use crate::fields::Fields;

/// Where those start that change from frame to frame. The ones before are always the same, except for segments.
const CHANGING: usize = 1024;
const COEFFICIENTS: usize = CHANGING + 416;
pub const SIZE: usize = COEFFICIENTS + 4 * 576;

/// Tables of `N` entries, which are `step` bytes from each other.
fn table<const N: usize, const M: usize>(fields: &Fields, at: usize, step: usize) -> [[u8; M]; N] {
    std::array::from_fn(|i| fields.array(CHANGING + at + i * step))
}

/// Tables with nine entries, the last of which are together elsewhere.
fn split<const N: usize>(fields: &Fields, at: usize, last: usize) -> [[u8; 9]; N] {
    let mut all: [[u8; 9]; N] = table(fields, at, 8);
    all.iter_mut().enumerate().for_each(|(i, t)| t[8] = fields.u8(CHANGING + last + i));
    all
}

/// How segments are told apart, and whether they are as before.
pub fn segments(fields: &Fields) -> ([u8; 7], [u8; 3]) {
    (fields.array(903), fields.array(910))
}

pub fn read(fields: &Fields) -> Probabilities {
    const VECTORS: usize = 315;
    let array = |at: usize| CHANGING + at;
    let vectors = |at: usize| CHANGING + VECTORS + at;
    let coefficient = |size: usize, plane: usize, is_inter: usize, band: usize, near: usize| {
        fields.array(COEFFICIENTS + size * 576 + (((plane * 2 + is_inter) * 6 + band) * 6 + near) * 4)
    };
    use std::array::from_fn;
    Probabilities {
        coefficients: from_fn(|s| from_fn(|p| from_fn(|i| from_fn(|b| from_fn(|n| coefficient(s, p, i, b, n)))))),
        skip: fields.array(array(311)),
        tx_8x8: table(fields, 112, 1),
        tx_16x16: table(fields, 114, 2),
        tx_32x32: table(fields, 118, 3),
        y_mode: split(fields, 128, 124),
        uv_mode: split(fields, 32, 288),
        // The first half is for frames that stand for themselves.
        partition: table(fields, 160 + 64, 4),
        inter_mode: table(fields, 0, 4),
        is_inter: fields.array(array(28)),
        comp_mode: fields.array(array(306)),
        comp_ref: fields.array(array(394)),
        single_ref: table(fields, 384, 2),
        filter: table(fields, 298, 2),
        joints: fields.array(vectors(0)),
        sign: fields.array(vectors(3)),
        class0: fields.array(vectors(5)),
        fraction: from_fn(|i| fields.array(vectors(7 + i * 3))),
        class0_high: fields.array(vectors(13)),
        high: fields.array(vectors(15)),
        classes: from_fn(|i| fields.array(vectors(17 + i * 10))),
        class0_fraction: from_fn(|i| from_fn(|j| fields.array(vectors(37 + (i * 2 + j) * 3)))),
        bits: from_fn(|i| fields.array(vectors(49 + i * 10))),
    }
}

#[test]
fn parts_are_at_their_places() {
    let mut data = vec![0; SIZE];
    data[903..913].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    // The last entry of a table for brightness, and the end of the vectors.
    data[1024 + 124 + 3] = 77;
    data[1024 + 383] = 66;
    data[SIZE - 2] = 55;
    let (all, (tree, same)) = (read(&Fields(&data)), segments(&Fields(&data)));
    assert_eq!((tree[6], same), (7, [8, 9, 10]));
    assert_eq!((all.y_mode[3][8], all.bits[1][9], all.coefficients[3][1][1][5][5][2]), (77, 66, 55));
}
