// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/head.rs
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


//! The form of heads. All of them are the same above the eyes, so that all hair fits.

use std::f32::consts::FRAC_PI_2;

use super::mesh::Point;

/// How high the middle is above the neck, and how far the skull goes from there to the side, up and to the front.
pub const MIDDLE: f32 = 33.0;
pub const SKULL: Point = [30.0, 33.0, 28.0];

/// What is below the middle.
#[derive(Clone, Copy)]
pub struct Jaw {
    /// How far down it goes.
    pub long: f32,
    /// 2 is round, and more than that has corners.
    pub square: f32,
    /// How much narrower the chin is.
    pub pointed: f32,
    /// How much wider the cheeks are.
    pub cheeks: f32,
}

/// By the numbers that programs know. The first six are those that the launcher has names for.
pub const JAWS: [Jaw; 12] = {
    const fn jaw(long: f32, square: f32, pointed: f32, cheeks: f32) -> Jaw {
        Jaw { long, square, pointed, cheeks }
    }
    [
        jaw(31.0, 2.3, 0.0, 0.0), jaw(28.5, 2.5, 0.0, 0.06), jaw(35.0, 2.3, 0.05, -0.03), jaw(29.0, 2.9, 0.0, 0.1),
        jaw(33.0, 2.0, 0.3, -0.02), jaw(30.0, 3.6, 0.0, 0.02), jaw(32.0, 2.2, 0.15, 0.07), jaw(33.0, 3.0, 0.0, -0.03),
        jaw(30.0, 2.0, 0.1, 0.1), jaw(35.0, 2.8, 0.1, 0.03), jaw(28.0, 2.1, 0.1, 0.0), jaw(33.0, 3.4, 0.1, 0.06),
    ]
};

/// A point of a head, which is larger by `more`. `up` goes from a quarter turn below the middle to one above it, and
/// `around` is 0 in front.
pub fn at(jaw: &Jaw, up: f32, around: f32, more: f32) -> Point {
    let (sin, cos) = up.clamp(-FRAC_PI_2, FRAC_PI_2).sin_cos();
    let cos = cos.max(0.0);
    let (high, ring, wide) = if sin >= 0.0 {
        (sin * (SKULL[1] + more), cos.powf(0.92), 1.0)
    } else {
        let cheeks = jaw.cheeks * 4.0 * -sin * (1.0 + sin);
        (sin * (jaw.long + more), cos.powf(2.0 / jaw.square) * (1.0 - jaw.pointed * sin * sin), 1.0 + cheeks)
    };
    // The chin is in front of the neck, and the face is a bit flat.
    let forward = if sin < 0.0 { 2.5 * sin * sin } else { 0.0 };
    let flat = 1.0 - 0.05 * around.cos().max(0.0).powi(4);
    [(SKULL[0] + more) * ring * wide * around.sin(), MIDDLE + high, (SKULL[2] + more) * ring * around.cos() * flat + forward]
}
