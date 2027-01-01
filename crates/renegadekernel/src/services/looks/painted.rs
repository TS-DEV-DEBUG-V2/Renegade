// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/painted.rs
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

//! Puts the pictures of a face together, as games do it: eyes, mouth and what else is on the mask, and the skin.
//!
//! A face is 64 wide and high here. Where each part goes for which number is as in games, so that a face looks the
//! same everywhere.

use std::f32::consts::PI;

use super::model::{Colors, Tone};
use super::picture::{Dot, Picture};
use super::{eyes, lines, mouths};
use crate::services::miis::{Mii, Part};

/// Red, green, blue, and how much of it is seen, each from 0 to 1.
pub struct Painting {
    pub side: usize,
    pub dots: Vec<[f32; 4]>,
}

impl Painting {
    /// From 0 to 1 to the right and down.
    pub fn at(&self, u: f32, v: f32) -> [f32; 4] {
        let place = |at: f32| ((at * self.side as f32) as usize).min(self.side - 1);
        self.dots[place(v) * self.side + place(u)]
    }

    fn empty(side: usize, tone: Tone, seen: f32) -> Painting {
        Painting { side, dots: vec![[tone[0], tone[1], tone[2], seen]; side * side] }
    }

    /// Lays a picture over what is there.
    fn add(&mut self, place: &Place, picture: &Picture, paint: impl Fn(Dot) -> [f32; 4]) {
        const FACE: f32 = 64.0;
        let unit = FACE / self.side as f32;
        let (sin, cos) = place.turn.sin_cos();
        let reach = place.size.0.hypot(place.size.1);
        let pixels = |middle: f32, from: f32| ((middle + from) / unit).clamp(0.0, self.side as f32) as usize;
        for y in pixels(place.at.1, -reach)..pixels(place.at.1, reach) {
            for x in pixels(32.0 + place.at.0, -reach)..pixels(32.0 + place.at.0, reach) {
                // Back to where it was before it was stretched and turned.
                let from = ((x as f32 + 0.5) * unit - 32.0 - place.at.0, (y as f32 + 0.5) * unit - place.at.1);
                let from = (from.0 / STRETCH.0, from.1 / STRETCH.1);
                let (along, down) = (from.0 * cos + from.1 * sin, from.1 * cos - from.0 * sin);
                let (u, v) = (along / place.size.0 + place.start, down / place.size.1 + 0.5);
                if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
                    continue;
                }
                let [r, g, b, part] = paint(picture.sample(if place.is_mirrored { 1.0 - u } else { u }, v));
                let old = &mut self.dots[y * self.side + x];
                let seen = part + old[3] * (1.0 - part);
                if seen > 0.0 {
                    let mix = |new: f32, old: f32, was: f32| (new * part + old * was * (1.0 - part)) / seen;
                    *old = [mix(r, old[0], old[3]), mix(g, old[1], old[3]), mix(b, old[2], old[3]), seen];
                }
            }
        }
    }

    /// Lays a picture over all of it.
    fn cover(&mut self, picture: &Picture, paint: impl Fn(Dot) -> [f32; 4]) {
        let side = self.side as f32;
        for (i, old) in self.dots.iter_mut().enumerate() {
            let at = |i: usize| (i as f32 + 0.5) / side;
            let [r, g, b, part] = paint(picture.sample(at(i % self.side), at(i / self.side)));
            for (old, new) in old.iter_mut().zip([r, g, b]) {
                *old += (new - *old) * part;
            }
        }
    }
}

/// Games make everything on a face a bit smaller than its numbers say.
const STRETCH: (f32, f32) = (0.889_614_64, 0.927_138_94);

/// Where a picture goes. The turn is around the place.
struct Place {
    /// From the middle of the face to the right, and down.
    at: (f32, f32),
    size: (f32, f32),
    turn: f32,
    /// Which part of the picture is at the place, from 0 at its left side to 1.
    start: f32,
    is_mirrored: bool,
}

/// How many steps of a turn these shapes have before the player turns them.
fn turned_eyes(shape: u8) -> f32 {
    if matches!(shape, 0 | 4) { 3.0 } else { 4.0 }
}

fn turned_brows(shape: u8) -> f32 {
    match shape {
        2 => 5.0,
        3 | 5 => 7.0,
        _ => 6.0,
    }
}

fn only(tone: Tone) -> impl Fn(Dot) -> [f32; 4] {
    move |dot| [tone[0], tone[1], tone[2], dot[0]]
}

/// Each layer has a color.
fn layers(tones: [Tone; 3]) -> impl Fn(Dot) -> [f32; 4] {
    move |dot| {
        let sum = |i: usize| (0..3).map(|layer| dot[layer] * tones[layer][i]).sum::<f32>().min(1.0);
        [sum(0), sum(1), sum(2), dot[3]]
    }
}

pub fn face(mii: &Mii, colors: &Colors, side: usize) -> Painting {
    const STEP: f32 = PI / 16.0;
    const DOWN: f32 = 1.076_094_3;
    const WHITE: Tone = [1.0; 3];
    // As fine as it is on the face: the largest things on it go over a quarter.
    let fine = side / 4;
    let get = |part| mii.get(part) as f32;
    let large = |part| 1.0 + 0.4 * get(part);
    let tall = |part| 0.64 + 0.12 * get(part);
    let mut all = Painting::empty(side, [0.0; 3], 0.0);
    // Two of something, of which the first is to the left. Both start at the side of the nose.
    let pair = |all: &mut Painting, apart: f32, down: f32, size: (f32, f32), turn: f32, picture: &Picture, paint: &dyn Fn(Dot) -> [f32; 4]| {
        for s in [-1.0, 1.0] {
            let (start, is_mirrored) = if s < 0.0 { (1.0, false) } else { (0.0, true) };
            all.add(&Place { at: (s * apart, down), size, turn: -s * turn, start, is_mirrored }, picture, paint);
        }
    };
    if let Some(mole) = lines::mole(mii.get(Part::Mole) as usize, fine) {
        let at = (get(Part::MoleX) * 1.779_229_3 - 14.234, get(Part::MoleY) * DOWN + 17.96);
        let size = (large(Part::MoleSize), large(Part::MoleSize));
        all.add(&Place { at, size, turn: 0.0, start: 0.5, is_mirrored: false }, &mole, only([0.07, 0.06, 0.06]));
    }
    let size = (5.343_75 * large(Part::EyeSize), 4.5 * large(Part::EyeSize) * tall(Part::EyeHeight));
    let shape = mii.get(Part::Eyes);
    let turn = (get(Part::EyeTurn) - turned_eyes(shape)) * STEP;
    let tones = layers([WHITE, WHITE, colors.eyes]);
    pair(&mut all, get(Part::EyeX) * STRETCH.0, get(Part::EyeY) * DOWN + 18.4515, size, turn, &eyes::eye(shape as usize, fine), &tones);
    let size = (5.0625 * large(Part::BrowSize), 4.5 * large(Part::BrowSize) * tall(Part::BrowHeight));
    let shape = mii.get(Part::Brows);
    let turn = (get(Part::BrowTurn) - turned_brows(shape)) * STEP;
    let down = get(Part::BrowY) * DOWN + 16.5498;
    pair(&mut all, get(Part::BrowX) * STRETCH.0, down, size, turn, &lines::brow(shape as usize, fine), &only(colors.brows));
    let size = (6.1875 * large(Part::MouthSize), 4.5 * large(Part::MouthSize) * tall(Part::MouthHeight));
    let place = Place { at: (0.0, get(Part::MouthY) * DOWN + 29.257), size, turn: 0.0, start: 0.5, is_mirrored: false };
    let dark = colors.mouth.map(|c| c * 0.6);
    all.add(&place, &mouths::mouth(mii.get(Part::Mouth) as usize, fine), layers([colors.mouth, dark, WHITE]));
    if let Some(mustache) = lines::mustache(mii.get(Part::Mustache) as usize, fine) {
        let size = (4.5 * large(Part::MustacheSize), 9.0 * large(Part::MustacheSize));
        pair(&mut all, 0.0, get(Part::MustacheY) * DOWN + 31.7636, size, 0.0, &mustache, &only(colors.beard));
    }
    all
}

pub fn skin(mii: &Mii, colors: &Colors, side: usize) -> Painting {
    let mut all = Painting::empty(side, colors.skin, 1.0);
    if let Some(makeup) = lines::makeup(mii.get(Part::Makeup) as usize, side, true) {
        all.cover(&makeup, |dot| dot);
    }
    if let Some(wrinkles) = lines::wrinkles(mii.get(Part::Wrinkles) as usize, side) {
        all.cover(&wrinkles, |dot| [colors.skin[0] * 0.55, colors.skin[1] * 0.45, colors.skin[2] * 0.4, dot[0]]);
    }
    if let Some(painted) = mii.get(Part::Beard).checked_sub(4) {
        all.cover(&lines::stubble(painted as usize, side), only(colors.beard));
    }
    all
}

#[test]
fn eyes_are_where_games_put_them() {
    let mii = Mii::new([1; 16], "");
    let face = face(&mii, &Colors::default(), 256);
    // As a game does it with usual looks: eyes start 1.8 and end 14.1 from the middle, and are 26 to 36.8 from above.
    let seen = |x: f32, y: f32| face.at((32.0 + x) / 64.0, y / 64.0)[3] > 0.5;
    assert!(seen(-8.0, 31.4) && seen(8.0, 31.4) && !seen(0.0, 31.4));
    assert!((0..64).all(|x| (0..64).all(|y| !seen(x as f32 - 32.0, y as f32) || (17..54).contains(&y) && (17..47).contains(&x))));
    // Both sides are the same.
    assert!((0..256).all(|y| (0..128).all(|x| (face.dots[y * 256 + x][3] - face.dots[y * 256 + 255 - x][3]).abs() < 0.02)));
}
