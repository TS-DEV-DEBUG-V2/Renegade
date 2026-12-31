// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/sprites.rs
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

//! Points that are larger than a pixel.

use super::stages::{machine, number, sides, white_triangle, EXIT, GEOMETRY};
use super::*;

const POINTS: (u32, [u32; 1]) = (0x586, [0]);

/// Points in three corners: the lower left one, the lower right one and the upper left one.
fn points(m: &mut Machine, more: &[(u32, Vec<u32>)]) {
    let targets = (0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]);
    let first = [targets, (0x487, vec![1]), (0x674, vec![0x3c]), (POINTS.0, POINTS.1.to_vec())];
    white_triangle(m, &[&first[..], more].concat());
}

#[test]
fn points_have_a_size() {
    let Some(mut m) = machine() else { return };
    let mut with = |size: u32| {
        // Which way they look must not matter.
        points(&mut m, &[(0x546, vec![(size as f32).to_bits()]), (0x646, vec![1, 0x900, 0x405])]);
        sides(&mut m, TARGET, SIDE)
    };
    assert_eq!(with(1), [false; 4]);
    // They nearly get to the middle, and pixels at the sides are looked at above it.
    assert_eq!(with(SIDE - 8), [false, true, false, false]);
    assert_eq!(with(SIDE + 16), [true; 4]);
}

#[test]
fn pixels_know_where_in_a_point_they_are() {
    let Some(mut m) = machine() else { return };
    // The place in both directions, as red and green.
    let place = |at: u64, r: u64| 0xe003_ff80_0ff7_ff00 | at << 28 | r;
    let code = [place(0x2e0, 0), place(0x2e4, 1), number(2, 0), number(3, 1f32.to_bits()), EXIT];
    m.write(CODE + GEOMETRY as u64, &shader(&[(18, 0xf)], &code));
    for from_top in [true, false] {
        let size = (0x546, vec![(SIDE as f32 * 2.0).to_bits()]);
        points(&mut m, &[size, (0x581, vec![(from_top as u32) << 2]), (0x850, vec![0x51, GEOMETRY])]);
        let mut pixels = Vec::new();
        m.renderer.picture(TARGET, &mut pixels).unwrap();
        // The last point is on top, with its middle in the upper left corner.
        for (x, y) in [(2, 5), (SIDE / 2, 4), (SIDE - 3, SIDE - 9)] {
            let at = |v: u32| 0.5 + (v as f32 + 0.5) / (SIDE as f32 * 2.0);
            let wanted = [at(x), if from_top { at(y) } else { 1.0 - at(y) }];
            let pixel = &pixels[((y * SIDE + x) * 4) as usize..][..2];
            for (is, wanted) in pixel.iter().zip(wanted) {
                assert!((*is as f32 / 255.0 - wanted).abs() < 0.01, "{pixel:?} at {x}, {y}, not {wanted}");
            }
        }
    }
}
