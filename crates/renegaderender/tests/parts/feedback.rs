// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/feedback.rs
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

//! Points that go to memory instead of to the screen.

use super::stages::{machine, sides, white_triangle};
use super::*;

#[test]
fn points_are_recorded() {
    let Some(mut m) = machine() else { return };
    let at = VERTICES + 0x800;
    let f = f32::to_bits;
    let words = |m: &Machine| -> Vec<f32> {
        let data = &m.memory[at as usize..at as usize + 0x50];
        data.chunks_exact(4).map(|w| f32::from_le_bytes(w.try_into().unwrap())).collect()
    };
    let set = [
        (0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]),
        (0x487, vec![1]),
        (0x360, vec![f(0.0); 4]),
        // Room for the points of one draw and a half, starting after the first word.
        (0xe0, vec![1, 0, at as u32, 0x4c, 4]),
        (0x1c0, vec![0, 3, 16]),
        // The second, first and last word of the position.
        (0xa00, vec![0x1f << 16 | 0x1c << 8 | 0x1d]),
        (0x1d1, vec![1]),
        (0xdf, vec![0]),
        (0x674, vec![0x3c]),
        (0x586, vec![4]),
        (0x35d, vec![0, 3]),
        (0x586, vec![4]),
        (0x35d, vec![0, 3]),
        // How many bytes there are now. The second draw did not have room for all of its points.
        (0x6c0, vec![0, 0x3_a010, 0, 0x1d00_5002]),
        // A semaphore, after which memory has to be right. The draw of the test comes after it.
        (0x6c0, vec![0, 0x3_a000, 1, 1 << 28]),
    ];
    white_triangle(&mut m, &set);
    let mut pixels = Vec::new();
    m.renderer.picture(TARGET, &mut pixels);
    assert!(pixels.chunks_exact(4).all(|p| p[..3] == [0; 3]), "nothing is drawn");
    let points = words(&m);
    assert_eq!(m.memory[0x3_a010..0x3_a014], 0x4cu32.to_le_bytes());
    // Points of the triangle are (-1, -1), (1, -1) and (-1, 1), as signed bytes.
    let mut right = vec![0.0; 20];
    for (i, [x, y]) in [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]].into_iter().enumerate() {
        right[1 + i * 4..4 + i * 4].copy_from_slice(&[y, x, 1.0]);
    }
    assert_eq!(points, right);
}

/// Points can be drawn before anything has put them in memory.
#[test]
fn recorded_points_are_drawn() {
    let Some(mut m) = machine() else { return };
    let targets = [(0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]), (0x487, vec![1]), (0x674, vec![0x3c])];
    white_triangle(&mut m, &targets);
    let right = sides(&mut m, TARGET, SIDE);
    assert!(right.contains(&true) && right.contains(&false));

    let at = VERTICES + 0x800;
    let mut set = targets.to_vec();
    set.extend([
        (0xe0, vec![1, 0, at as u32, 0x40, 4]),
        (0x1c0, vec![0, 3, 16]),
        (0xa00, vec![0x1e << 16 | 0x1d << 8 | 0x1c]),
        (0x1d1, vec![1]),
        (0xdf, vec![0]),
        (0x586, vec![4]),
        (0x35d, vec![0, 3]),
        // They become the attribute: three floats, after the first word.
        (0x1d1, vec![0]),
        (0xdf, vec![1]),
        (0x458, vec![4 << 7 | 2 << 21 | 7 << 27]),
        (0x700, vec![1 << 12 | 16, 0, at as u32]),
        (0x7c0, vec![0, at as u32 + 0x3f]),
    ]);
    white_triangle(&mut m, &set);
    assert_eq!(sides(&mut m, TARGET, SIDE), right);
    assert_eq!(m.memory[at as usize..at as usize + 0x40], [0; 0x40], "nobody had to look at memory");
}
