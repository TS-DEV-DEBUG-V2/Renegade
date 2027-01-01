// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/hair.rs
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


//! Makes hair from what is known of a cut: a shell around the skull that ends at a line, and things on it.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::cuts::{Cut, Extra, Line};
use super::face::Use;
use super::head::{Jaw, JAWS, MIDDLE, SKULL};
use super::mesh::{Mesh, Point};
use super::{head, Detail};

/// How high the lowest hair is at some angle, above the middle of the head. In front, the angle is 0.
fn end(line: &Line, around: f32) -> f32 {
    let side = around.abs();
    let smooth = |from: f32, to: f32| {
        let t = ((side - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // To the side that it is combed to, it is lower.
    let parted = if line.part == 0.0 { 0.0 } else { line.part * ((around * 1.1 - 0.5).sin() + 0.35) };
    let teeth = if line.teeth == 0.0 { 0.0 } else { line.teeth * (1.0 - ((around * line.count).sin()).abs()) };
    let front = line.front - parted - teeth - line.arch * (side / 0.9).min(1.0).powi(2);
    let ears = line.side - teeth * 0.5;
    let front = front + (ears - front) * smooth(0.85, 1.2);
    front + (line.back - front) * smooth(1.45, 2.0)
}

/// A point on the outside, or on the inside, which is how hair looks thick at its end.
fn shell(cut: &Cut, jaw: &Jaw, around: f32, v: f32, thick: f32) -> Point {
    let line = end(&cut.line, around);
    let waves = cut.waves.0 * (around * cut.waves.1).sin() * (v * cut.waves.2).sin();
    let more = thick + waves * thick.min(1.0);
    let lowest = (line / (SKULL[1] + more)).clamp(-1.0, 1.0);
    if line >= 0.0 || !cut.falls {
        // Along the skull.
        let long = if line < 0.0 { jaw.long + more } else { SKULL[1] + more };
        let low = if line < 0.0 { (line / long).clamp(-1.0, 1.0).asin() } else { lowest.asin() };
        let at = head::at(jaw, FRAC_PI_2 + (low - FRAC_PI_2) * v, around, more);
        return [at[0], at[1] - MIDDLE, at[2]];
    }
    // Around the skull, and then straight down.
    const TURN: f32 = 0.55;
    let at = head::at(jaw, FRAC_PI_2 * (1.0 - (v / TURN).min(1.0)), around, more);
    let fallen = ((v - TURN) / (1.0 - TURN)).max(0.0);
    let inward = 1.0 + cut.flare * fallen * fallen;
    [at[0] * inward, at[1] - MIDDLE + line * fallen, at[2] * inward]
}

pub fn hair(cut: &Cut, with: Use, detail: Detail) -> Mesh {
    let mut mesh = Mesh::default();
    let jaw = &JAWS[0];
    let (columns, rows) = if detail == Detail::High { (72, 18) } else { (56, 14) };
    // Hats are made for heads with little hair.
    let squeeze = |high: f32| if with == Use::UnderHat { ((6.0 - high) / 12.0).clamp(0.0, 1.0) } else { 1.0 };
    if cut.thick > 0.0 {
        let outside = |around: f32, v: f32| {
            let at = shell(cut, jaw, around, v, cut.thick);
            let thin = shell(cut, jaw, around, v, 0.5);
            let part = squeeze(at[1]);
            std::array::from_fn(|i| thin[i] + (at[i] - thin[i]) * part)
        };
        mesh.join(Mesh::surface(columns, rows, |u, v| (outside((u - 0.5) * TAU, v), [u, v])));
        // From the end of the hair back to the skin.
        mesh.join(Mesh::surface(columns, 1, |u, v| {
            let around = (u - 0.5) * TAU;
            let (from, to) = (outside(around, 1.0), shell(cut, jaw, around, 1.0, -1.5));
            let to = if cut.falls && from[1] < 0.0 { [to[0] * 0.8, from[1] + 2.0, to[2] * 0.8] } else { to };
            (std::array::from_fn(|i| from[i] + (to[i] - from[i]) * v), [u, v])
        }));
        if cut.falls {
            // Its inside, which is seen next to the neck.
            mesh.join(Mesh::surface(columns, 3, |u, v| {
                let around = (0.5 - u) * TAU;
                let at = outside(around, 1.0);
                let high = 6.0 + (at[1] - 4.0) * v;
                ([at[0] * 0.8, high, at[2] * 0.8], [u, v])
            }));
        }
    }
    // Many small things need fewer corners each.
    let (round, long) = match (detail, cut.extras.len() > 24) {
        (Detail::High, false) => (20, 14),
        (Detail::High, true) => (12, 8),
        (_, false) => (12, 8),
        _ => (8, 5),
    };
    for extra in &cut.extras {
        let is_on_top = |high: f32| with == Use::UnderHat && high > 4.0;
        match *extra {
            Extra::Ball(at, size) if !is_on_top(at[1]) => mesh.join(Mesh::ellipsoid(at, size, round, long)),
            Extra::Lock(from, middle, to, thick) if !is_on_top(from[1]) => {
                // Round at its start, and with a point at its end.
                mesh.join(Mesh::tube(round, long, |t| {
                    let mix = |a: f32, b: f32, c: f32| a * (1.0 - t) * (1.0 - t) + 2.0 * b * t * (1.0 - t) + c * t * t;
                    let shape = (t * 14.0).clamp(0.0, 1.0).sqrt() * (1.0 - t).max(0.0).powf(0.7);
                    (std::array::from_fn(|i| mix(from[i], middle[i], to[i])), thick * shape)
                }));
            }
            _ => {}
        }
    }
    mesh
}

/// Points around the head, for locks that stand on it: where they start, and the direction they go to.
pub fn on_skull(up: f32, around: f32) -> (Point, Point) {
    let at = head::at(&JAWS[0], up, around, 0.0);
    let at = [at[0], at[1] - MIDDLE, at[2]];
    (at, super::mesh::unit([at[0] / SKULL[0], at[1] / SKULL[1], at[2] / SKULL[2]]))
}

#[test]
fn hair_leaves_the_eyes_free() {
    for i in 0..super::packed::HAIRS {
        let mesh = hair(&super::cuts::cut(i), Use::Free, Detail::Mid);
        assert!(mesh.corners.len() < 6000);
        for c in &mesh.corners {
            assert!(c.at.iter().chain(&c.normal).all(|v| v.is_finite()));
            let is_on_face = c.at[2] > 20.0 && c.at[0].abs() < 14.0;
            assert!(!is_on_face || c.at[1] > 2.0, "{i}: {:?}", c.at);
        }
    }
    assert!((end(&Line { front: 10.0, side: 0.0, back: -9.0, ..Line::default() }, TAU / 2.0) + 9.0).abs() < 1e-3);
}
