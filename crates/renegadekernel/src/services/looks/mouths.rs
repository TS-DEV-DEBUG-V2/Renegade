// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/mouths.rs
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


//! Mouths.

use super::picture::{bow, distance, is_in, Dot, Picture};
use super::vary;

/// The color that the player chose, in the darker form that programs have for lines and for what is behind the teeth.
const DARK: Dot = [0.0, 1.0, 0.0, 1.0];
/// The same color for tongues and lips.
const LIPS: Dot = [1.0, 0.0, 0.0, 1.0];
const TEETH: Dot = [0.0, 0.0, 1.0, 1.0];

/// By the numbers that programs know. Those with names in the launcher come first here.
fn kind(number: usize) -> usize {
    match number {
        23 => 0,
        0..=6 => number + 1,
        34 | 36 => 3,
        _ => [0, 2, 4, 1, 5, 3, 6, 7, 0, 8][number % 10],
    }
}

pub fn mouth(number: usize, side: usize) -> Picture {
    let kind = kind(number);
    let more = |what: usize| if number < 7 || number == 23 { 0.5 } else { vary(number, what) };
    let (wide, high, line) = (0.52 + more(0) * 0.3, 0.3 + more(1) * 0.4, 0.085 + more(2) * 0.05);
    Picture::new(side, 4, [0.0, 1.0, 0.0, 0.0], move |x, y| {
        let is_on = |bow: &[(f32, f32)]| distance(x, y, bow) < line;
        // Open below a straight line.
        let open = |grow: f32, deep: f32| y > -0.35 - grow && is_in(x, y, (0.0, -0.35), (wide + grow, deep + grow));
        match kind {
            0 => is_on(&bow((0.0, -0.12), wide, high * 0.7, 0.0)).then_some(DARK),
            1 => is_on(&[(-wide * 0.8, 0.0), (wide * 0.8, 0.0)]).then_some(DARK),
            2 if open(0.0, high * 1.3) => Some(TEETH),
            2 => open(line * 0.9, high * 1.3).then_some(DARK),
            3 if open(0.0, high * 1.8) => {
                let deep = high * 1.8;
                if y < -0.35 + deep * 0.24 {
                    return Some(TEETH);
                }
                Some(if is_in(x, y, (0.0, -0.35 + deep), (wide * 0.62, deep * 0.45)) { LIPS } else { DARK })
            }
            3 => open(line * 0.6, high * 1.8).then_some(DARK),
            4 => is_on(&bow((0.0, 0.2), wide * 0.85, -high * 0.6, 0.0)).then_some(DARK),
            5 => is_on(&bow((0.0, 0.0), wide * 0.42, high * 0.35, 0.0)).then_some(DARK),
            6 => is_on(&bow((0.0, 0.0), wide * 0.85, high * 0.45, -0.18)).then_some(DARK),
            7 => {
                if distance(x, y, &bow((0.0, 0.0), wide * 0.7, 0.06, 0.0)) < line * 0.5 {
                    return Some(DARK);
                }
                let upper = [-1.0, 1.0].iter().any(|s| is_in(x, y, (s * wide * 0.32, -0.04), (wide * 0.45, 0.26)));
                (upper && y < 0.05 || is_in(x, y, (0.0, 0.04), (wide * 0.72, 0.34)) && y >= 0.0).then_some(LIPS)
            }
            // A smile with a tongue.
            _ => {
                if is_on(&bow((0.0, -0.2), wide, high * 0.6, 0.0)) {
                    return Some(DARK);
                }
                (y > 0.0 && is_in(x, y, (wide * 0.3, 0.05), (0.2, 0.42))).then_some(LIPS)
            }
        }
    })
}
