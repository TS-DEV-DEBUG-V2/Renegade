// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/eyes.rs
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


//! Eyes. Each picture is one of them, and games turn it around for the other one. The nose is to the left of it.

use super::picture::{bow, distance, is_in, Dot, Picture};
use super::vary;

/// Programs have their own color for the first layer, which is not black. Without any layer it is.
const BLACK: Dot = [0.0, 0.0, 0.0, 1.0];
const WHITE: Dot = [0.0, 1.0, 0.0, 1.0];
/// The color that the player chose.
const IRIS: Dot = [0.0, 0.0, 1.0, 1.0];

#[derive(Clone, Copy)]
enum Kind {
    Happy,
    Dot,
    /// Half of its size to the side and up, how much of it the iris is, and how much the lid covers.
    Open { wide: f32, high: f32, iris: f32, lid: f32, lashes: usize },
    Closed,
}

/// By the numbers that programs know. The first eight have names in the launcher.
fn kind(number: usize) -> Kind {
    let open = |wide, high, iris, lid, lashes| Kind::Open { wide, high, iris, lid, lashes };
    match number {
        0 | 60 => Kind::Happy,
        1 => Kind::Dot,
        2 => open(0.42, 0.66, 0.78, 0.0, 0),
        3 => open(0.5, 0.6, 0.72, 0.5, 0),
        4 => open(0.58, 0.64, 0.7, 0.0, 0),
        5 => open(0.46, 0.64, 0.76, 0.0, 3),
        6 => open(0.64, 0.34, 0.66, 0.0, 0),
        7 | 61 => Kind::Closed,
        _ => {
            let more = |what: usize| vary(number, what);
            match number % 9 {
                0 => Kind::Happy,
                4 => Kind::Dot,
                8 => Kind::Closed,
                _ => {
                    let lid = if more(3) > 0.6 { more(4) * 0.55 } else { 0.0 };
                    let lashes = if more(5) > 0.6 { 1 + (more(6) * 2.9) as usize } else { 0 };
                    open(0.4 + more(0) * 0.24, 0.38 + more(1) * 0.3, 0.6 + more(2) * 0.25, lid, lashes)
                }
            }
        }
    }
}

/// One of them. It is drawn with the nose to the left, and games want it to the right.
pub fn eye(number: usize, side: usize) -> Picture {
    let kind = kind(number);
    let more = if number < 8 { 0.5 } else { vary(number, 7) };
    Picture::new(side, 4, [0.0; 4], move |x, y| match kind {
        Kind::Happy => (distance(x, y, &bow((0.0, 0.18), 0.55, -0.35 - more * 0.25, 0.0)) < 0.1).then_some(BLACK),
        Kind::Closed => (distance(x, y, &bow((0.0, 0.0), 0.55, 0.1 + more * 0.2, 0.0)) < 0.09).then_some(BLACK),
        Kind::Dot => {
            let size = 0.2 + more * 0.1;
            if is_in(x, y, (size * 0.3, -size * 0.4), (size * 0.26, size * 0.3)) {
                return Some(WHITE);
            }
            is_in(x, y, (0.0, 0.0), (size, size * 1.25)).then_some(IRIS)
        }
        Kind::Open { wide, high, iris, lid, lashes } => {
            let edge = 0.07;
            let top = -high + lid * high * 1.3;
            let is_inside = is_in(x, y, (0.0, 0.0), (wide, high));
            // The lid is a thick line from one side to the other.
            let line = if lid > 0.0 { top + 0.1 * (x / wide).powi(2) } else { f32::MIN };
            for i in 0..lashes {
                let angle = 0.35 + i as f32 * 0.38;
                let (out, up) = (angle.cos(), angle.sin());
                let start = (out * wide, (-up * high).max(top));
                if distance(x, y, &[start, (start.0 + out * 0.26, start.1 - up * 0.22 - 0.04)]) < 0.05 {
                    return Some(BLACK);
                }
            }
            if lid > 0.0 && (y - line).abs() < 0.075 && x.abs() < wide + 0.1 {
                return Some(BLACK);
            }
            if y < line {
                return None;
            }
            if !is_inside {
                return is_in(x, y, (0.0, 0.0), (wide + edge, high + edge)).then_some(BLACK);
            }
            // It looks a bit to the nose, and down when the lid is low.
            let (at, size) = ((-wide * 0.08, high * lid * 0.25 + 0.04), (wide * iris, (high * iris).max(wide * 0.5)));
            if is_in(x, y, (at.0 + size.0 * 0.32, at.1 - size.1 * 0.42), (size.0 * 0.24, size.0 * 0.28)) {
                return Some(WHITE);
            }
            if is_in(x, y, at, (size.0 * 0.55, size.1 * 0.58)) {
                return Some(BLACK);
            }
            Some(if is_in(x, y, at, size) { IRIS } else { WHITE })
        }
    })
    .mirrored()
}

#[test]
fn eyes_have_all_layers() {
    for i in 0..62 {
        assert!(eye(i, 32).blocks().iter().any(|&b| b == 255), "{i}");
    }
    assert_ne!(eye(2, 32).blocks(), eye(4, 32).blocks());
}
