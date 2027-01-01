// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/statue.rs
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

//! Shows a figure in 3D. It is drawn by the processor, which is fast enough for something this small, and only again when
//! something about it changes.

use std::thread;

use image::RgbImage;
use renegadekernel::mii_model::{model, Colors, Piece, Surface};
use renegadekernel::{Mii, MiiPart as Part};

use super::face::{color, SHIRTS};

/// From where it is seen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    /// How far it is turned to the right, and how far one looks from above, as angles.
    pub turn: f32,
    pub tilt: f32,
    /// How much is seen: 0 is the face, and 1 is everything.
    pub far: f32,
}

impl View {
    pub const FACE: View = View { turn: 0.0, tilt: 0.0, far: 0.0 };
}

pub struct Statue(Vec<Piece>);

/// A corner as it is on the screen. What is in front has a larger `near`.
#[derive(Clone, Copy, Default)]
struct Spot {
    x: f32,
    y: f32,
    near: f32,
    normal: [f32; 3],
    uv: [f32; 2],
}

type Pixel = ([f32; 3], f32);

fn colors(mii: &Mii) -> Colors {
    let tone = |color: [u8; 3]| color.map(|c| c as f32 / 255.0);
    let by = |part| tone(color(mii.get(part)));
    Colors {
        skin: tone(super::face::skin(mii.get(Part::Skin))),
        hair: by(Part::HairColor),
        eyes: by(Part::EyeColor),
        brows: by(Part::BrowColor),
        mouth: by(Part::MouthColor),
        beard: by(Part::BeardColor),
        glasses: by(Part::GlassesColor),
        shirt: tone(SHIRTS[mii.get(Part::Color) as usize % SHIRTS.len()].1),
    }
}

impl Statue {
    pub fn new(mii: &Mii) -> Statue {
        Statue(model(mii, &colors(mii)))
    }

    /// A picture that is as wide as it is high. Parts of it are drawn at the same time.
    pub fn draw(&self, view: View, side: usize) -> RgbImage {
        const PARTS: usize = 4;
        let spots: Vec<Vec<Spot>> = self.0.iter().map(|piece| place(piece, view, side as f32)).collect();
        let mut dots: Vec<Pixel> = (0..side * side).map(|i| (behind((i / side) as f32 / side as f32), f32::MIN)).collect();
        let rows = side.div_ceil(PARTS);
        thread::scope(|scope| {
            for (i, part) in dots.chunks_mut(rows * side).enumerate() {
                let (spots, pieces) = (&spots, &self.0);
                scope.spawn(move || pieces.iter().zip(spots).for_each(|(piece, spots)| fill(part, side, i * rows, piece, spots)));
            }
        });
        RgbImage::from_fn(side as u32, side as u32, |x, y| {
            image::Rgb(dots[y as usize * side + x as usize].0.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
        })
    }

    /// The face from the front, with smooth edges.
    pub fn face(&self, side: u32) -> RgbImage {
        image::imageops::thumbnail(&self.draw(View::FACE, side as usize * 2), side, side)
    }
}

/// What is behind it, from the top to the bottom.
fn behind(v: f32) -> [f32; 3] {
    const TOP: [f32; 3] = [0.64, 0.82, 0.95];
    const LOW: [f32; 3] = [0.90, 0.95, 0.98];
    std::array::from_fn(|i| TOP[i] + (LOW[i] - TOP[i]) * v)
}

fn place(piece: &Piece, view: View, side: f32) -> Vec<Spot> {
    const AWAY: f32 = 420.0;
    // What is in the middle, and how much is seen above and below it.
    let (middle, half) = (36.0 + (3.0 - 36.0) * view.far, 50.0 + (86.0 - 50.0) * view.far);
    let ((sin, cos), (up, along)) = (view.turn.sin_cos(), view.tilt.sin_cos());
    let turn = |[x, y, z]: [f32; 3]| {
        let (x, z) = (x * cos + z * sin, z * cos - x * sin);
        [x, y * along - z * up, z * along + y * up]
    };
    piece.mesh.corners.iter().map(|corner| {
        let [x, y, near] = turn([corner.at[0], corner.at[1] - middle, corner.at[2]]);
        let scale = AWAY / (AWAY - near) * side / 2.0 / half;
        Spot { x: side / 2.0 + x * scale, y: side / 2.0 - y * scale, near, normal: turn(corner.normal), uv: corner.uv }
    }).collect()
}

/// Draws a piece to the rows from `first` on.
fn fill(dots: &mut [Pixel], side: usize, first: usize, piece: &Piece, spots: &[Spot]) {
    let rows = dots.len() / side;
    for triangle in &piece.mesh.triangles {
        let [a, b, c] = triangle.map(|i| spots[i as usize]);
        let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
        if area.abs() < 1e-6 {
            continue;
        }
        let range = |a: f32, b: f32, c: f32, least: usize, most: usize| {
            let (from, to) = (a.min(b).min(c).floor(), a.max(b).max(c).ceil());
            (from.max(least as f32) as usize).min(most)..(to.max(least as f32) as usize).min(most)
        };
        for y in range(a.y, b.y, c.y, first, first + rows) {
            for x in range(a.x, b.x, c.x, 0, side) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let at_b = ((px - a.x) * (c.y - a.y) - (c.x - a.x) * (py - a.y)) / area;
                let at_c = ((b.x - a.x) * (py - a.y) - (px - a.x) * (b.y - a.y)) / area;
                let at_a = 1.0 - at_b - at_c;
                if at_a < 0.0 || at_b < 0.0 || at_c < 0.0 {
                    continue;
                }
                let mix = |a: f32, b: f32, c: f32| a * at_a + b * at_b + c * at_c;
                let near = mix(a.near, b.near, c.near);
                let (old, old_near) = &mut dots[(y - first) * side + x];
                if near < *old_near {
                    continue;
                }
                let (tone, seen, shine) = match &piece.surface {
                    Surface::Plain(tone) => (*tone, 1.0, 0.0),
                    Surface::Shiny(tone) => (*tone, 1.0, 0.22),
                    Surface::Painted(painting) => {
                        let [r, g, b, seen] = painting.at(mix(a.uv[0], b.uv[0], c.uv[0]), mix(a.uv[1], b.uv[1], c.uv[1]));
                        ([r, g, b], seen, 0.0)
                    }
                };
                if seen < 0.02 {
                    continue;
                }
                let light = lit(std::array::from_fn(|i| mix(a.normal[i], b.normal[i], c.normal[i])), shine);
                for (old, tone) in old.iter_mut().zip(tone) {
                    *old += (tone * light.0 + light.1 - *old) * seen;
                }
                if seen > 0.5 {
                    *old_near = near;
                }
            }
        }
    }
}

/// How bright something is, and how much white is added to it. The light comes from above, a bit from the left.
fn lit(normal: [f32; 3], shine: f32) -> (f32, f32) {
    const LIGHT: [f32; 3] = [-0.35, 0.58, 0.735];
    // Halfway between the light and the eye.
    const HALF: [f32; 3] = [-0.188, 0.311, 0.931];
    let long = normal.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    // The inside is seen from behind.
    let sign = if normal[2] < 0.0 { -1.0 } else { 1.0 } / long;
    let along = |with: [f32; 3]| (0..3).map(|i| normal[i] * sign * with[i]).sum::<f32>();
    (0.62 + 0.44 * along(LIGHT).max(0.0), shine * along(HALF).max(0.0).powi(14))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_can_be_told_from_the_others() {
        use crate::ui::face::*;
        let all: [(Part, &[(u8, &str)]); 9] = [
            (Part::Face, &FACE), (Part::Hair, &HAIR), (Part::Eyes, &EYE), (Part::Brows, &BROW), (Part::Nose, &NOSE),
            (Part::Mouth, &MOUTH), (Part::Beard, &BEARD), (Part::Mustache, &MUSTACHE), (Part::Glasses, &GLASS),
        ];
        for (part, shapes) in all {
            let mut seen = std::collections::HashSet::new();
            for &(value, name) in shapes {
                let mut mii = Mii::new([1; 16], "");
                mii.set(part, value);
                assert_eq!(mii.get(part), value);
                assert!(seen.insert(Statue::new(&mii).draw(View::FACE, 160).into_raw()), "{part:?} {name}");
            }
        }
    }

    #[test]
    fn it_can_be_turned() {
        let statue = Statue::new(&Mii::new([1; 16], ""));
        let pictures = [0.0, 1.5, 3.1].map(|turn| statue.draw(View { turn, tilt: 0.1, far: 1.0 }, 128));
        assert!(pictures[0] != pictures[1] && pictures[1] != pictures[2]);
        // The corners stay free, and the middle does not.
        let free = behind(0.0).map(|c| (c * 255.0).round() as u8);
        for picture in &pictures {
            assert_eq!(picture.get_pixel(0, 0).0, free);
            assert_ne!(picture.get_pixel(64, 40).0, picture.get_pixel(0, 40).0);
        }
    }

    #[test]
    #[ignore = "only for looking at what it draws"]
    fn pictures_from_all_sides() {
        let started = std::time::Instant::now();
        let mut sheet = RgbImage::new(1536, 1024);
        let looks: [&[(Part, u8)]; 2] = [
            &[(Part::Gender, 1), (Part::Hair, 12), (Part::HairColor, 7), (Part::Eyes, 5), (Part::EyeColor, 12), (Part::Makeup, 1), (Part::Color, 7)],
            &[(Part::Hair, 35), (Part::HairColor, 1), (Part::Mustache, 1), (Part::Glasses, 1), (Part::Color, 4), (Part::Beard, 2), (Part::Mole, 1)],
        ];
        for (row, parts) in looks.iter().enumerate() {
            let mut mii = Mii::new([1; 16], "");
            parts.iter().for_each(|&(part, value)| mii.set(part, value));
            let statue = Statue::new(&mii);
            println!("made after {:?}", started.elapsed());
            for (i, (turn, far)) in [(0.0, 0.0), (0.7, 0.0), (0.5, 1.0)].into_iter().enumerate() {
                let picture = statue.draw(View { turn, tilt: 0.05, far }, 512);
                println!("drawn after {:?}", started.elapsed());
                image::imageops::replace(&mut sheet, &picture, i as i64 * 512, row as i64 * 512);
            }
        }
        sheet.save("../../target/statue.png").unwrap();
    }
}
