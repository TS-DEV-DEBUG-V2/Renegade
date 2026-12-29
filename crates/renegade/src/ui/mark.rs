// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/mark.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! The shape of the logo. The build also uses this file, for the icon of the program.

pub type Shape = &'static [(f32, f32)];

/// In a square of 64 units.
pub const BLADE: Shape = &[(7.0, 5.0), (24.0, 5.0), (24.0, 41.0), (7.0, 60.0)];
pub const BOLT: Shape = &[
    (28.5, 5.0), (47.0, 5.0), (58.0, 16.0), (58.0, 28.0), (49.0, 37.0), (60.0, 59.0), (43.5, 59.0), (28.5, 30.0),
    (28.5, 26.5), (41.5, 26.5), (44.0, 24.0), (44.0, 19.5), (41.5, 17.0), (28.5, 17.0),
];

pub fn is_inside(shape: Shape, x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut before = shape[shape.len() - 1];
    for &point in shape {
        if (point.1 > y) != (before.1 > y) && x < (before.0 - point.0) * (y - point.1) / (before.1 - point.1) + point.0 {
            inside = !inside;
        }
        before = point;
    }
    inside
}

/// Draws one half or both, white at the top and red below, as RGBA that is not premultiplied.
pub fn draw(side: usize, shapes: &[Shape]) -> Vec<u8> {
    const FINE: usize = 4;
    let mut out = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let at = |v: usize, i: usize| (v as f32 + (i as f32 + 0.5) / FINE as f32) * 64.0 / side as f32;
            let hit = |i: usize| shapes.iter().any(|s| is_inside(s, at(x, i % FINE), at(y, i / FINE)));
            let covered = (0..FINE * FINE).filter(|&i| hit(i)).count();
            // From hot orange at the top left to deep red at the bottom right.
            let t = (x as f32 * 0.35 + y as f32) / (side as f32 * 1.35);
            let color = |from: f32, to: f32| (from + (to - from) * t) as u8;
            out.extend([color(255.0, 226.0), color(98.0, 14.0), color(66.0, 52.0)]);
            out.push((covered * 255 / (FINE * FINE)) as u8);
        }
    }
    out
}
