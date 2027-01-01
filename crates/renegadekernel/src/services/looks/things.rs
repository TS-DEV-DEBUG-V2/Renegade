// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/things.rs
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


//! Noses, beards, and the surface for glasses.

use std::f32::consts::PI;

use super::head::{self, JAWS, MIDDLE};
use super::mesh::Mesh;
use super::{vary, Detail};

/// Around the place where it grows out of the face, for a size that games make a bit larger.
pub fn nose(number: usize, detail: Detail) -> Mesh {
    let (columns, rows) = if detail == Detail::High { (24, 16) } else { (14, 10) };
    let ball = |at, size| Mesh::ellipsoid(at, size, columns, rows);
    let more = |what: usize| if number < 6 { 0.0 } else { vary(number, what) * 2.0 - 1.0 };
    // From the top to the tip, and how wide and thick that is.
    let bridge = |high: f32, wide: f32, out: f32| {
        let mut nose = Mesh::ellipsoid([0.0, high * 0.35, out * 0.15], [wide * 0.62, high, out * 0.8], columns, rows);
        nose.join(Mesh::ellipsoid([0.0, -high * 0.3, out * 0.35], [wide, wide * 0.85, out * 0.9], columns, rows));
        nose
    };
    // The first six are those with names in the launcher.
    match if number < 6 { number } else { [0, 1, 4, 2, 3][number % 5] } {
        0 => ball([0.0; 3], [3.6 + more(0) * 0.8, 3.3 + more(1) * 0.6, 3.6 + more(2) * 0.6]),
        1 => ball([0.0; 3], [2.9 + more(0) * 0.5, 2.5 + more(1) * 0.4, 2.7 + more(2) * 0.5]),
        2 => bridge(7.0 + more(0) * 1.2, 3.0 + more(1) * 0.5, 4.0 + more(2) * 0.6),
        3 => bridge(4.6 + more(0) * 0.8, 2.1 + more(1) * 0.3, 5.2 + more(2)),
        4 => {
            let wide = 3.2 + more(0) * 0.5;
            let mut nose = ball([0.0; 3], [wide, 2.9, 3.6]);
            [-1.0, 1.0].into_iter().for_each(|s| nose.join(ball([s * wide * 0.95, -0.5, -0.4], [1.9, 1.7, 2.2])));
            nose
        }
        _ => {
            let mut nose = Mesh::default();
            [-1.0, 1.0].into_iter().for_each(|s| nose.join(ball([s * 1.7, 0.0, 0.0], [0.8, 0.7, 0.9])));
            nose
        }
    }
}

/// The first is none. Games paint those with the numbers from 4 on onto the face.
pub fn beard(number: usize, detail: Detail) -> Mesh {
    let (columns, rows) = if detail == Detail::High { (40, 16) } else { (24, 10) };
    let (wide, top, thick, long) = match number {
        1 => (0.45, 9.5, 2.8, 2.5),
        2 => (0.95, 9.0, 2.4, 1.0),
        3 => (1.75, 15.0, 2.4, 1.5),
        _ => return Mesh::default(),
    };
    Mesh::surface(columns, rows, |u, v| {
        let around = (u - 0.5) * 2.0 * wide;
        // To the sides, it goes up to the ears. Its edges are at the skin.
        let side = (around / wide).abs();
        let top = if number == 3 { 7.5 + (top - 7.5 + 12.0) * side.powi(3) } else { top * (1.0 - side * side * 0.6) };
        let (from, to) = (((top - MIDDLE) / JAWS[0].long).clamp(-1.0, 0.0).asin(), -PI / 2.0 + 0.02);
        let edge = (v * 5.0).min(1.0).min((1.0 - side) * 5.0).max(0.0).sqrt();
        let mut at = head::at(&JAWS[0], from + (to - from) * v, around, thick * edge - 0.4);
        at[1] -= long * v * (1.0 - side * side);
        (at, [u, v])
    })
}

/// The middle half of the picture is in front of the eyes, and the rest goes back to the ears.
pub fn glasses(detail: Detail) -> Mesh {
    let columns = if detail == Detail::High { 48 } else { 32 };
    Mesh::surface(columns, 4, |u, v| {
        let x = u * 2.0 - 1.0;
        let high = (0.5 - v) * 30.0;
        // A bit round in front, and then straight back.
        let (front, back) = (x.abs().min(0.8) / 0.8, (x.abs() - 0.8).max(0.0) / 0.2);
        ([x.signum() * (front * 30.5 + back * 0.8), high, 1.6 - 9.0 * front.powi(3) - 20.0 * back], [u, v])
    })
}

#[test]
fn all_noses_are_small() {
    for i in 0..18 {
        let [least, most] = nose(i, Detail::Mid).bounds();
        assert!(least.iter().all(|&v| v > -9.0) && most.iter().all(|&v| v < 12.0) && most[2] > 0.5, "{i}");
    }
    assert!(beard(0, Detail::Mid).triangles.is_empty() && (1..4).all(|i| beard(i, Detail::Mid).bounds()[0][1] < 2.0));
}
