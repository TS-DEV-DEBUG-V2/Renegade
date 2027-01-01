// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/lines.rs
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


//! Everything else that is painted: eyebrows, mustaches, glasses and moles, and what is on the skin.
//!
//! Pictures of the skin go around the whole head. The face is in the middle half of their width, with the eyes in the
//! middle and the chin at the lower end.

use super::picture::{bow, distance, is_in, Picture};
use super::vary;

fn sure(is_there: bool) -> f32 {
    is_there as u8 as f32
}

/// One of them. It is drawn with the nose to the left, and games want it to the right.
pub fn brow(number: usize, side: usize) -> Picture {
    let more = |what: usize| if number < 6 || number == 6 { 0.5 } else { vary(number, what) };
    // How much its middle is higher, how much lower its outer end is, and how thick it is.
    let (bend, tilt, thick) = match number {
        6 => (0.22, 0.02, 0.14),
        0 => (0.0, 0.0, 0.14),
        1 => (0.12, 0.0, 0.24),
        2 => (0.0, -0.2, 0.15),
        3 => (0.08, 0.2, 0.13),
        4 => (0.18, 0.0, 0.075),
        _ => (more(0) * 0.3, more(1) * 0.4 - 0.2, 0.07 + more(2) * 0.16),
    };
    let wide = 0.56 + more(3) * 0.14;
    Picture::shade(side, move |x, y| {
        // Thinner at its outer end.
        let here = thick * (0.85 - 0.4 * (x / wide).clamp(-1.0, 1.0));
        sure(distance(x, y, &bow((0.0, 0.0), wide, -bend, tilt)) < here)
    })
    .mirrored()
}

/// Half of one, with the middle of the face to the right.
pub fn mustache(number: usize, side: usize) -> Option<Picture> {
    (number > 0).then(|| {
        Picture::shade(side, move |x, y| {
            // From the middle of the face.
            let x = x + 1.0;
            sure(match number {
                1 => is_in(x, y, (0.55, 0.0), (0.72, 0.3)) && y < 0.28 - 0.1 * x,
                2 => distance(x, y, &[(0.0, -0.05), (0.7, -0.02), (1.35, 0.1)]) < 0.075,
                3 => distance(x, y, &[(0.0, 0.0), (0.5, 0.14), (1.05, 0.1), (1.4, -0.14), (1.42, -0.34)]) < 0.13 - x * 0.04,
                4 => x < 0.38 && y.abs() < 0.24,
                _ => distance(x, y, &[(0.0, -0.1), (0.75, 0.0), (1.15, 0.3), (1.2, 0.72)]) < 0.15,
            })
        })
        .mirrored()
    })
}

/// How much is seen, and how bright it is in the color that the player chose.
pub fn glasses(number: usize, side: usize) -> Option<Picture> {
    if number == 0 {
        return None;
    }
    let more = |what: usize| if number < 6 { 0.5 } else { vary(number, what) };
    let kind = if number < 6 { number } else { 1 + number % 5 };
    // Half of the size of a lens, how square it is, and its frame.
    let (wide, high, power) = match kind {
        1 => (9.0 + more(0), 9.0 + more(0), 2),
        2 => (9.0 + more(0), 7.0 + more(1), 8),
        3 => (10.5 + more(0), 6.0 + more(1), 4),
        4 => (9.0 + more(0), 5.5 + more(1), 4),
        _ => (10.5 + more(0), 7.5 + more(1), 4),
    };
    let (apart, frame) = (12.8, 1.3 + more(2) * 0.6);
    Some(Picture::shade_and_light(side, move |x, y| {
        // As large as they are on the face.
        let (x, y) = (x.abs() * 38.0, y * 15.0);
        let is_in = |less: f32| ((x - apart) / (wide - less)).abs().powi(power) + (y / (high - less)).abs().powi(power) <= 1.0;
        let is_open_above = kind == 4 && y < -high * 0.2;
        if is_in(0.0) && !is_in(frame) && !is_open_above || is_open_above && is_in(0.0) && y < -high + frame * 1.4 {
            return Some((1.0, 1.0));
        }
        if is_in(frame) {
            return (kind == 5).then_some((0.8, 0.25));
        }
        let is_between = x < apart - wide + frame && (y + 1.5).abs() < frame * 0.6;
        let is_arm = x > apart + wide - frame && (y + 1.5).abs() < frame * 0.7;
        (is_between || is_arm).then_some((1.0, 1.0))
    }))
}

pub fn mole(number: usize, side: usize) -> Option<Picture> {
    (number > 0).then(|| Picture::shade(side, |x, y| sure(x.hypot(y) < 0.8)))
}

/// Beards that are only painted: one with an edge, and one that was not shaved for some days.
pub fn stubble(number: usize, side: usize) -> Picture {
    Picture::shade(side, move |x, y| {
        let around = (x.abs() / 0.5).min(1.5);
        let top = 0.3 - 0.25 * around.powi(3);
        let is_lips = is_in(x, y, (0.0, 0.34), (0.15, 0.1));
        if around > 1.05 || is_lips {
            return 0.0;
        }
        if number == 0 { sure(y > top + 0.03) } else { ((y - top) * 7.0).clamp(0.0, 1.0) * 0.45 }
    })
}

pub fn wrinkles(number: usize, side: usize) -> Option<Picture> {
    (number > 0).then(|| {
        Picture::shade(side, move |x, y| {
            let x = x.abs();
            let near = |points: &[(f32, f32)], thick: f32| distance(x * 1.6, y, points) < thick;
            sure(match number {
                1 => near(&[(0.17, 0.2), (0.25, 0.28), (0.27, 0.36)], 0.011),
                2 => near(&[(0.2, 0.1), (0.3, 0.13), (0.38, 0.1)], 0.011),
                3 => near(&[(0.0, 0.5), (0.05, 0.49)], 0.014),
                4 => (0..3).any(|i| near(&[(0.0, -0.3 - i as f32 * 0.05), (0.2, -0.29 - i as f32 * 0.05)], 0.008)),
                5 => (0..3).any(|i| near(&[(0.5, -0.02), (0.58, -0.06 + i as f32 * 0.05)], 0.009)),
                6 => near(&[(0.03, -0.16), (0.03, -0.08)], 0.009),
                7 => near(&[(0.17, 0.2), (0.29, 0.34)], 0.011) || near(&[(0.2, 0.1), (0.36, 0.1)], 0.009),
                8 => near(&[(0.36, 0.2), (0.33, 0.34)], 0.011),
                9 => near(&[(0.0, 0.58), (0.0, 0.66)], 0.011),
                10 => near(&[(0.2, 0.08), (0.3, 0.1)], 0.009) || near(&[(0.22, 0.12), (0.34, 0.13)], 0.009),
                _ => near(&[(0.17, 0.2), (0.27, 0.36)], 0.014) || near(&[(0.0, -0.3), (0.2, -0.28)], 0.01),
            })
        })
    })
}

/// It has its own colors.
pub fn makeup(number: usize, side: usize, is_srgb: bool) -> Option<Picture> {
    if number == 0 {
        return None;
    }
    let tone = |color: [f32; 3], part: f32| {
        let color = if is_srgb { color } else { color.map(|v: f32| v.powf(2.2)) };
        Some([color[0], color[1], color[2], part])
    };
    const BLUSH: [f32; 3] = [0.98, 0.42, 0.42];
    const FRECKLES: [f32; 3] = [0.62, 0.34, 0.18];
    let shadow = [[0.35, 0.5, 0.85], [0.5, 0.35, 0.75], [0.3, 0.65, 0.5], [0.85, 0.45, 0.35]][number % 4];
    Some(Picture::new(side, 4, [1.0, 0.7, 0.7, 0.0], move |x, y| {
        let x = x.abs();
        // Softer to the outside.
        let cheek = 1.0 - ((x - 0.2) / 0.075).hypot((y - 0.2) / 0.085);
        let lid = is_in(x, y, (0.14, -0.06), (0.095, 0.07));
        match number {
            1 | 2 | 3 | 7 if cheek > 0.0 => tone(BLUSH, (cheek * 2.0).min(1.0) * if number == 2 { 0.8 } else { 0.5 }),
            4 | 5 | 6 | 7 if lid => tone(shadow, 0.55),
            8 | 9 => {
                let dots = [(0.13, 0.12), (0.17, 0.15), (0.21, 0.12), (0.15, 0.19), (0.2, 0.19), (0.24, 0.16)];
                dots.iter().any(|d| is_in(x, y, *d, (0.008, 0.013))).then(|| tone(FRECKLES, 0.8)).flatten()
            }
            10 if (0.3..0.36).contains(&x) && (0.1..0.26).contains(&y) => tone([0.9, 0.15, 0.15], 0.9),
            11 if y > 0.2 && (x - 0.2).hypot(y * 0.5) < 0.25 => tone([0.45, 0.35, 0.3], 0.35),
            _ => None,
        }
    }))
}

#[test]
fn none_is_none() {
    assert!(mustache(0, 32).is_none() && glasses(0, 32).is_none() && mole(0, 32).is_none() && wrinkles(0, 32).is_none() && makeup(0, 32, true).is_none());
    assert!((1..20).all(|i| glasses(i, 32).unwrap().blocks().iter().any(|&b| b > 200)));
}
