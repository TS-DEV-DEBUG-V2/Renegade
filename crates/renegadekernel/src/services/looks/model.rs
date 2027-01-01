// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/model.rs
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

//! A whole Mii in 3D, for pictures of it outside of games. It has the same head as in games, and a simple body.

use super::face::{self, Use};
use super::mesh::{add, scaled, Mesh, Point};
use super::painted::{self, Painting};
use super::{cuts, hair, lines, things, Detail};
use crate::services::miis::{Mii, Part};

/// Red, green and blue, each from 0 to 1.
pub type Tone = [f32; 3];

/// The colors behind the numbers that programs know.
#[derive(Clone, Default, Debug)]
pub struct Colors {
    pub skin: Tone,
    pub hair: Tone,
    pub eyes: Tone,
    pub brows: Tone,
    pub mouth: Tone,
    pub beard: Tone,
    pub glasses: Tone,
    pub shirt: Tone,
}

pub enum Surface {
    Plain(Tone),
    Shiny(Tone),
    /// Something painted, which can be missing at some places.
    Painted(Painting),
}

/// Something to draw. Those with missing places come last.
pub struct Piece {
    pub mesh: Mesh,
    pub surface: Surface,
}

/// Makes it larger around its own start, and then moves it.
fn placed(mut mesh: Mesh, by: f32, to: Point) -> Mesh {
    mesh.corners.iter_mut().for_each(|c| c.at = add(scaled(c.at, by), to));
    mesh
}

fn mirrored(mut mesh: Mesh) -> Mesh {
    for corner in &mut mesh.corners {
        corner.at[0] = -corner.at[0];
        corner.normal[0] = -corner.normal[0];
    }
    mesh.triangles.iter_mut().for_each(|t| t.swap(1, 2));
    mesh
}

/// The neck starts at 0, and everything here is below it.
fn body(mii: &Mii, colors: &Colors, all: &mut Vec<Piece>) {
    const PANTS: Tone = [0.27, 0.28, 0.33];
    const SHOES: Tone = [0.16, 0.14, 0.15];
    // From 0 to 1.
    let part = |part| mii.get(part) as f32 / Mii::limits(part).2 as f32;
    let (long, wide) = (0.72 + 0.56 * part(Part::Height), 0.78 + 0.5 * part(Part::Build));
    let fit = |at: Point| [at[0] * wide, at[1] * long, at[2] * wide];
    let plain = |mesh, tone| Piece { mesh, surface: Surface::Plain(tone) };
    // How far down, and how wide it is there.
    const SHAPE: [(f32, f32); 7] = [(1.0, 7.0), (-4.0, 9.5), (-9.0, 14.0), (-18.0, 15.0), (-30.0, 17.5), (-38.0, 18.5), (-39.0, 0.0)];
    let shirt = Mesh::surface(32, 24, |u, v| {
        let at = v.clamp(0.0, 1.0) * (SHAPE.len() - 1) as f32;
        let i = (at as usize).min(SHAPE.len() - 2);
        let mix = |a: f32, b: f32| a + (b - a) * (at - i as f32);
        let (y, r) = (mix(SHAPE[i].0, SHAPE[i + 1].0), mix(SHAPE[i].1, SHAPE[i + 1].1));
        let (sin, cos) = ((u - 0.5) * std::f32::consts::TAU).sin_cos();
        (fit([r * sin, y, r * 0.78 * cos]), [u, v])
    });
    all.push(plain(shirt, colors.shirt));
    for s in [-1.0, 1.0] {
        let line = |from: Point, to: Point, v: f32| add(scaled(from, 1.0 - v), scaled(to, v));
        let mut arm = Mesh::tube(16, 8, |v| (fit(line([s * 11.0, -10.0, 0.0], [s * 24.0, -31.0, 3.0], v)), (5.2 - v) * wide));
        arm.join(Mesh::ellipsoid(fit([s * 11.0, -10.0, 0.0]), [5.2 * wide; 3], 18, 12));
        let leg = Mesh::tube(16, 8, |v| (fit(line([s * 8.5, -34.0, 0.0], [s * 9.5, -66.0, 0.0], v)), (7.6 - v * 1.2) * wide));
        let hand = Mesh::ellipsoid(fit([s * 25.5, -34.0, 3.4]), [5.4, 5.6, 5.4], 18, 12);
        let shoe = Mesh::ellipsoid(add(fit([s * 9.8, -66.0, 0.0]), [0.0, -1.0, 3.5]), [7.2 * wide, 4.6, 11.0], 18, 12);
        all.extend([plain(arm, colors.shirt), plain(leg, PANTS), plain(hand, colors.skin), plain(shoe, SHOES)]);
    }
}

pub fn model(mii: &Mii, colors: &Colors) -> Vec<Piece> {
    const FINE: Detail = Detail::High;
    const SIDE: usize = 512;
    let mut all = Vec::new();
    body(mii, colors, &mut all);
    let get = |part| mii.get(part) as f32;
    let shape = mii.get(Part::Face) as usize;
    let [hair_at, nose_at, beard_at] = face::places(shape);
    all.push(Piece { mesh: face::head(shape, FINE), surface: Surface::Painted(painted::skin(mii, colors, SIDE / 2)) });
    // As games move and size them.
    let nose_y = nose_at[1] - 1.5 * (get(Part::NoseY) - 8.0);
    let nose = placed(things::nose(mii.get(Part::Nose) as usize, FINE), 0.4 + 0.175 * get(Part::NoseSize), [0.0, nose_y, nose_at[2]]);
    all.push(Piece { mesh: nose, surface: Surface::Plain(colors.skin) });
    let hair = placed(hair::hair(&cuts::cut(mii.get(Part::Hair) as usize), Use::Free, FINE), 1.0, hair_at);
    let hair = if mii.get(Part::HairFlip) != 0 { mirrored(hair) } else { hair };
    all.push(Piece { mesh: hair, surface: Surface::Shiny(colors.hair) });
    if (1..4).contains(&mii.get(Part::Beard)) {
        let beard = placed(things::beard(mii.get(Part::Beard) as usize, FINE), 1.0, beard_at);
        all.push(Piece { mesh: beard, surface: Surface::Plain(colors.beard) });
    }
    all.push(Piece { mesh: face::mask(shape, FINE), surface: Surface::Painted(painted::face(mii, colors, SIDE)) });
    if let Some(glasses) = lines::glasses(mii.get(Part::Glasses) as usize, SIDE / 2) {
        let at = [0.0, nose_at[1] + 5.0 - 1.5 * (get(Part::GlassesY) - 11.0), nose_at[2] + 2.0];
        let tone = colors.glasses;
        let painted = (0..SIDE * SIDE).map(|i| {
            let place = |i: usize| (i as f32 + 0.5) / SIDE as f32;
            let [light, seen, ..] = glasses.sample(place(i % SIDE), place(i / SIDE));
            [tone[0] * light, tone[1] * light, tone[2] * light, seen]
        });
        let painted = Painting { side: SIDE, dots: painted.collect() };
        let mesh = placed(things::glasses(FINE), 0.4 + 0.15 * get(Part::GlassesSize), at);
        all.push(Piece { mesh, surface: Surface::Painted(painted) });
    }
    all
}

#[test]
fn all_looks_have_a_model() {
    let mut mii = Mii::new([1; 16], "");
    for part in [Part::Face, Part::Hair, Part::HairFlip, Part::Eyes, Part::Brows, Part::Nose, Part::Mouth, Part::Beard, Part::Mustache, Part::Glasses, Part::Mole, Part::Height] {
        let (least, usual, most) = Mii::limits(part);
        for value in [least, most] {
            mii.set(part, value);
            for piece in model(&mii, &Colors::default()) {
                assert!(piece.mesh.triangles.iter().flatten().all(|&i| (i as usize) < piece.mesh.corners.len()), "{part:?} {value}");
                assert!(piece.mesh.corners.iter().all(|c| c.at.iter().chain(&c.normal).all(|v| v.is_finite())), "{part:?} {value}");
            }
        }
        mii.set(part, usual);
    }
}
