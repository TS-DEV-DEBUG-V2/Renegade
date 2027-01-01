// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/face.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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


//! Heads, and the surface in front of them that eyes and mouths are painted on.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::head::{self, JAWS, MIDDLE};
use super::mesh::{Mesh, Point};
use super::packed::FACES;
use super::Detail;

/// Whether there is a hat on the hair.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Use {
    Free,
    UnderHat,
}

/// How much of a head the picture with eyes and mouth goes over, to each side.
const MASK: f32 = 46.0;
/// Where games put noses, above the neck and in front of it. They move them from there.
const NOSE: f32 = 26.5;

/// Where things are that go on hair: in front, at the side and on top. Each has a place and a direction.
pub const HAT_PLACES: [Point; 6] =
    [[0.0, 20.0, 27.0], [0.0; 3], [27.0, 14.0, 0.0], [0.0, 0.0, -FRAC_PI_2], [0.0, 35.0, 0.0], [0.0; 3]];

/// Where hair, nose and beard are on a head. Hair starts at its middle, and beards at the chin of the first one.
pub fn places(face: usize) -> [Point; 3] {
    let jaw = &JAWS[face % FACES];
    let nose = head::at(jaw, ((NOSE - MIDDLE) / jaw.long).asin(), 0.0, 0.0);
    [[0.0, MIDDLE, 0.0], [0.0, NOSE, nose[2] - 0.6], [0.0, JAWS[0].long - jaw.long, 0.0]]
}

/// The picture on it has wrinkles and beards, and goes around the whole head.
pub fn head(face: usize, detail: Detail) -> Mesh {
    let (columns, rows) = if detail == Detail::High { (64, 40) } else { (40, 26) };
    Mesh::surface(columns, rows, |u, v| (head::at(&JAWS[face % FACES], FRAC_PI_2 - v * PI, (u - 0.5) * TAU, 0.0), [u, v]))
}

/// Just above the skin, so that it is always seen.
pub fn mask(face: usize, detail: Detail) -> Mesh {
    const ABOVE: f32 = 0.18;
    let (columns, rows) = if detail == Detail::High { (40, 40) } else { (26, 26) };
    Mesh::surface(columns, rows, |u, v| {
        let at = head::at(&JAWS[face % FACES], 0.95 - v * 2.35, (u - 0.5) * 2.7, ABOVE);
        // As seen from the front.
        (at, [0.5 + at[0] / MASK / 2.0, 0.5 - (at[1] - MIDDLE) / MASK / 2.0])
    })
}

#[test]
fn masks_are_above_all_heads() {
    for (i, jaw) in JAWS.iter().enumerate() {
        for corner in mask(i, Detail::Mid).corners {
            let [x, y, z] = corner.at;
            assert!(corner.uv.iter().all(|v| (0.0..=1.0).contains(v)), "{i}: {corner:?}");
            assert!(z > 0.0 && y > -3.0 && x.abs() < 36.0, "{i}: {corner:?}");
        }
        // The nose sticks out, and does not fly.
        let skin = head::at(jaw, ((NOSE - MIDDLE) / jaw.long).asin(), 0.0, 0.0);
        assert!((places(i)[1][2] - skin[2]).abs() < 1.0);
    }
}
