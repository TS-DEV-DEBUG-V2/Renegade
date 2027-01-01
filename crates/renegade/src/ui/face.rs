// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/face.rs
//   Part of: renegaderender - drawing through WebGPU, and showing finished pictures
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

//! Draws a figure. All shapes are our own and made of a few lines and ellipses: nothing here comes from the console, so
//! games may show the same numbers in another way.

use image::{Rgb, RgbImage};
use renegadekernel::{Mii, MiiPart as Part};

use crate::accounts::SIZE;

type Color = [u8; 3];
type Spot = (f32, f32);

const DARK: Color = [38, 30, 34];
const WHITE: Color = [250, 250, 250];

/// Favorite colors, for the shirt.
pub const SHIRTS: [(&str, Color); 12] = [
    ("Red", [214, 48, 44]), ("Orange", [240, 128, 32]), ("Yellow", [248, 212, 48]), ("Light green", [132, 210, 52]),
    ("Green", [28, 128, 60]), ("Blue", [40, 72, 176]), ("Light blue", [72, 170, 226]), ("Pink", [240, 104, 150]),
    ("Purple", [122, 54, 166]), ("Brown", [92, 62, 34]), ("White", [232, 232, 232]), ("Black", [44, 42, 46]),
];

pub const SKINS: [(&str, Color); 6] = [
    ("Light", [252, 214, 178]), ("Warm", [246, 186, 128]), ("Tan", [216, 142, 88]), ("Rosy", [250, 184, 158]),
    ("Brown", [146, 88, 52]), ("Dark", [94, 56, 38]),
];

/// The first colors that programs know, which are for hair.
pub const HAIRS: [(&str, Color); 8] = [
    ("Black", [40, 34, 36]), ("Dark brown", [72, 42, 24]), ("Red brown", [108, 40, 22]), ("Brown", [128, 76, 34]),
    ("Grey", [136, 134, 140]), ("Olive", [96, 82, 42]), ("Light brown", [158, 110, 46]), ("Blond", [222, 182, 86]),
];

/// Those from 8 on.
pub const EYES: [(&str, Color); 6] = [
    ("Black", [32, 28, 32]), ("Grey", [108, 112, 116]), ("Brown", [108, 62, 34]), ("Olive", [106, 104, 44]),
    ("Blue", [60, 92, 176]), ("Green", [52, 124, 88]),
];

/// Those from 19 on.
pub const MOUTHS: [(&str, Color); 5] = [
    ("Orange", [210, 92, 46]), ("Red", [206, 40, 38]), ("Pink", [238, 92, 92]), ("Apricot", [240, 160, 120]), ("Dark", [110, 56, 44]),
];

/// Those from 14 on.
pub const GLASSES: [(&str, Color); 5] = [
    ("Brown", [110, 66, 26]), ("Red", [172, 30, 30]), ("Blue", [34, 52, 112]), ("Orange", [200, 104, 24]), ("Grey", [126, 120, 118]),
];

/// A color by the number that programs use. We only know names for those above.
fn color(number: u8) -> Color {
    let of = |list: &[(&str, Color)], first: u8| number.checked_sub(first).and_then(|i| list.get(i as usize)).map(|c| c.1);
    of(&HAIRS, 0).or(of(&EYES, 8)).or(of(&GLASSES, 14)).or(of(&MOUTHS, 19)).unwrap_or([120, 110, 116])
}

fn darker(color: Color, by: f32) -> Color {
    color.map(|c| (c as f32 * by) as u8)
}

struct Canvas(RgbImage);

impl Canvas {
    /// Fills what is inside, with smooth edges. Nothing outside of `bounds` is looked at.
    fn fill(&mut self, bounds: [f32; 4], color: Color, inside: impl Fn(f32, f32) -> bool) {
        const STEPS: u32 = 3;
        let side = SIZE as f32;
        let [x0, y0, x1, y1] = bounds.map(|v| v.clamp(0.0, side));
        for y in y0 as u32..(y1.ceil() as u32).min(SIZE) {
            for x in x0 as u32..(x1.ceil() as u32).min(SIZE) {
                let at = |i: u32| (i as f32 + 0.5) / STEPS as f32;
                let hits = (0..STEPS * STEPS).filter(|i| inside(x as f32 + at(i % STEPS), y as f32 + at(i / STEPS))).count();
                let part = hits as f32 / (STEPS * STEPS) as f32;
                let Rgb(old) = *self.0.get_pixel(x, y);
                let mix = std::array::from_fn(|i| (old[i] as f32 + (color[i] as f32 - old[i] as f32) * part).round() as u8);
                self.0.put_pixel(x, y, Rgb(mix));
            }
        }
    }

    fn ellipse(&mut self, (cx, cy): Spot, (rx, ry): Spot, angle: f32, color: Color) {
        let (sin, cos) = angle.sin_cos();
        let most = rx.max(ry) + 1.0;
        self.fill([cx - most, cy - most, cx + most, cy + most], color, |x, y| {
            let (x, y) = (x - cx, y - cy);
            let (x, y) = (x * cos + y * sin, y * cos - x * sin);
            (x / rx).powi(2) + (y / ry).powi(2) <= 1.0
        });
    }

    /// A line with round ends through all points.
    fn line(&mut self, points: &[Spot], width: f32, color: Color) {
        let r = width / 2.0;
        let edge = |pick: fn(&Spot) -> f32, sign: f32| points.iter().map(|p| pick(p) * sign).fold(f32::MIN, f32::max) + r + 1.0;
        let bounds = [-edge(|p| p.0, -1.0), -edge(|p| p.1, -1.0), edge(|p| p.0, 1.0), edge(|p| p.1, 1.0)];
        self.fill(bounds, color, |x, y| {
            points.windows(2).any(|pair| {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                (x - ax - dx * along).powi(2) + (y - ay - dy * along).powi(2) <= r * r
            })
        });
    }

    /// From one side to the other, with the middle lower by `bend`.
    fn curve(&mut self, (cx, cy): Spot, half: f32, bend: f32, tilt: f32, width: f32, color: Color) {
        const STEPS: usize = 12;
        let points: Vec<_> = (0..=STEPS).map(|i| {
            let t = i as f32 / STEPS as f32 * 2.0 - 1.0;
            (cx + t * half, cy + bend * (1.0 - t * t) + t * tilt)
        }).collect();
        self.line(&points, width, color);
    }

    fn ring(&mut self, (cx, cy): Spot, (rx, ry): Spot, power: i32, width: f32, color: Color) {
        let is_in = move |x: f32, y: f32, less: f32| {
            ((x - cx) / (rx - less)).abs().powi(power) + ((y - cy) / (ry - less)).abs().powi(power) <= 1.0
        };
        self.fill([cx - rx - 1.0, cy - ry - 1.0, cx + rx + 1.0, cy + ry + 1.0], color, |x, y| is_in(x, y, 0.0) && !is_in(x, y, width));
    }
}

/// The middle of the head.
const HEAD: Spot = (128.0, 122.0);

/// The place of a value in the list of those that can be chosen, or some place for any other.
fn style(mii: &Mii, part: Part, all: &[(u8, &str)]) -> usize {
    let value = mii.get(part);
    all.iter().position(|v| v.0 == value).unwrap_or(value as usize % all.len())
}

/// The shapes that can be chosen, by the numbers that programs get.
pub const FACE: [(u8, &str); 6] = [(0, "Oval"), (1, "Round"), (2, "Long"), (3, "Wide"), (4, "Pointed"), (5, "Square")];
pub const HAIR: [(u8, &str); 12] = [
    (33, "Short"), (30, "None"), (12, "Long"), (34, "Side part"), (13, "Bob"), (35, "Spiky"), (14, "Bun"), (15, "Ponytail"),
    (36, "Curly"), (37, "Fringe"), (38, "Mohawk"), (16, "Pigtails"),
];
pub const EYE: [(u8, &str); 8] =
    [(2, "Oval"), (4, "Round"), (1, "Dots"), (0, "Happy"), (3, "Sleepy"), (5, "Lashes"), (6, "Narrow"), (7, "Closed")];
pub const BROW: [(u8, &str); 6] = [(6, "Curved"), (0, "Straight"), (1, "Thick"), (2, "Angry"), (3, "Worried"), (4, "Thin")];
pub const NOSE: [(u8, &str); 6] = [(1, "Small"), (0, "Round"), (2, "Long"), (3, "Pointed"), (4, "Wide"), (5, "Dots")];
pub const MOUTH: [(u8, &str); 8] = [
    (23, "Smile"), (0, "Straight"), (1, "Grin"), (2, "Open"), (3, "Sad"), (4, "Small"), (5, "Crooked"), (6, "Full lips"),
];
pub const BEARD: [(u8, &str); 6] = [(0, "None"), (1, "Goatee"), (2, "Chin"), (3, "Full"), (4, "Long"), (5, "Stubble")];
pub const MUSTACHE: [(u8, &str); 6] = [(0, "None"), (1, "Thick"), (2, "Thin"), (3, "Curled"), (4, "Short"), (5, "Drooping")];
pub const GLASS: [(u8, &str); 6] = [(0, "None"), (1, "Round"), (2, "Square"), (3, "Wide"), (4, "Half"), (5, "Sunglasses")];

/// A picture of the head and the shoulders, as large as those of accounts.
pub fn draw(mii: &Mii) -> RgbImage {
    let get = |part| mii.get(part) as f32;
    // How far a number is from the usual one.
    let off = |part| mii.get(part) as f32 - Mii::limits(part).1 as f32;
    let size = |part| (1.0 + off(part) * 0.13).max(0.4);
    let shirt = SHIRTS[mii.get(Part::Color) as usize % SHIRTS.len()].1;
    let mut c = Canvas(RgbImage::from_fn(SIZE, SIZE, |_, y| {
        let down = y as f32 / SIZE as f32;
        Rgb(shirt.map(|v| (v as f32 * 0.25 + 205.0 - down * 45.0).min(255.0) as u8))
    }));
    let skin = SKINS[mii.get(Part::Skin) as usize % SKINS.len()].1;
    let shade = darker(skin, 0.86);
    let hair = color(mii.get(Part::HairColor));
    let face = style(mii, Part::Face, &FACE);
    let (rx, ry) = [(60.0, 72.0), (66.0, 68.0), (54.0, 78.0), (70.0, 68.0), (60.0, 76.0), (62.0, 70.0)][face];
    let (cx, cy) = HEAD;
    let cut = style(mii, Part::Hair, &HAIR);

    // Hair behind the head.
    let back = darker(hair, 0.8);
    match cut {
        2 => c.fill([0.0, 50.0, 256.0, 226.0], back, |x, y| (x - cx).abs() < rx + 14.0 && y > cy - 30.0 && y < 224.0 - ((x - cx) / 20.0).powi(2)),
        4 => c.fill([0.0, 50.0, 256.0, 190.0], back, |x, y| (x - cx).abs() < rx + 14.0 && y > cy - 30.0 && y < 182.0),
        6 => c.ellipse((cx, cy - ry - 14.0), (26.0, 22.0), 0.0, back),
        7 => c.ellipse((cx + rx + 14.0, cy + 6.0), (18.0, 52.0), -0.25, back),
        11 => [-1.0, 1.0].into_iter().for_each(|s| c.ellipse((cx + s * (rx + 18.0), cy + 20.0), (17.0, 44.0), -s * 0.2, back)),
        _ => {}
    }

    // Body, neck, ears and head.
    let wide = 62.0 + off(Part::Build) * 0.3;
    c.ellipse((cx, 268.0), (wide, 62.0), 0.0, shirt);
    c.line(&[(cx, cy + 50.0), (cx, 210.0)], 38.0, shade);
    for s in [-1.0, 1.0] {
        c.ellipse((cx + s * rx, cy + 8.0), (11.0, 16.0), 0.0, shade);
    }
    c.fill([cx - rx - 1.0, cy - ry - 1.0, cx + rx + 1.0, cy + ry + 1.0], skin, |x, y| {
        let (x, y) = ((x - cx) / rx, (y - cy) / ry);
        let x = if face == 4 && y > 0.0 { x * (1.0 + y * 0.35) } else { x };
        let power = if face == 5 { 3 } else { 2 };
        x.abs().powi(power) + y.abs().powi(power) <= 1.0
    });
    if get(Part::Makeup) > 0.0 {
        let blush = std::array::from_fn(|i| ((skin[i] as u16 * 2 + [240, 90, 100][i]) / 3) as u8);
        [-1.0, 1.0].into_iter().for_each(|s| c.ellipse((cx + s * 36.0, cy + 30.0), (12.0, 8.0), 0.0, blush));
    }
    if get(Part::Wrinkles) > 0.0 {
        [-1.0, 1.0].into_iter().for_each(|s| c.line(&[(cx + s * 24.0, cy + 26.0), (cx + s * 31.0, cy + 40.0)], 2.0, shade));
    }

    // Beard below the mouth, which the mouth is drawn on.
    let beard = color(mii.get(Part::BeardColor));
    let chin = cy + ry;
    match style(mii, Part::Beard, &BEARD) {
        1 => c.ellipse((cx, chin - 8.0), (14.0, 12.0), 0.0, beard),
        2 => c.ellipse((cx, chin - 5.0), (28.0, 11.0), 0.0, beard),
        kind @ (3 | 4) => {
            let long = if kind == 4 { 22.0 } else { 3.0 };
            c.fill([cx - rx - 2.0, cy, cx + rx + 2.0, chin + long], beard, |x, y| {
                let (dx, dy) = ((x - cx) / (rx + 1.0), (y - cy) / (ry + long));
                let is_face = dx * dx + dy * dy <= 1.0;
                is_face && y > cy + 12.0 && ((x - cx) / (rx * 0.74)).powi(2) + ((y - cy - 6.0) / (ry * 0.72)).powi(2) > 1.0
            });
        }
        5 => {
            let mix = std::array::from_fn(|i| ((skin[i] as u16 * 3 + beard[i] as u16) / 4) as u8);
            c.fill([cx - rx, cy, cx + rx, chin], mix, |x, y| {
                let in_face = |a: f32| ((x - cx) / (rx * a)).powi(2) + ((y - cy) / (ry * a)).powi(2) <= 1.0;
                in_face(1.0) && y > cy + 24.0 && !(in_face(0.74) && y < cy + 42.0)
            });
        }
        _ => {}
    }

    // Eyes and eyebrows.
    let (look, iris) = (style(mii, Part::Eyes, &EYE), color(mii.get(Part::EyeColor)));
    let (ew, eh) = (11.0 * size(Part::EyeSize), 14.0 * size(Part::EyeSize) * (1.0 + off(Part::EyeHeight) * 0.13));
    let brow = style(mii, Part::Brows, &BROW);
    let brows = color(mii.get(Part::BrowColor));
    for s in [-1.0, 1.0] {
        let at = (cx + s * (26.0 + off(Part::EyeX) * 3.0), cy + 6.0 + off(Part::EyeY) * 4.0);
        let turn = s * off(Part::EyeTurn) * 0.12;
        match look {
            0 | 1 | 5 | 6 => {
                let (w, h) = [(1.0, 1.0), (1.2, 1.0), (1.0, 1.0), (1.25, 0.55)][[0, 1, 0, 0, 0, 2, 3][look]];
                let (w, h) = (ew * w, eh * h);
                c.ellipse(at, (w + 1.8, h + 1.8), turn, DARK);
                c.ellipse(at, (w, h), turn, WHITE);
                c.ellipse((at.0 - s * 1.5, at.1 + 1.0), (w * 0.66, h * 0.72), turn, iris);
                c.ellipse((at.0 - s * 1.5, at.1 + 1.0), (w * 0.32, h * 0.36), turn, DARK);
                c.ellipse((at.0 - s * 1.5 + 2.5, at.1 - h * 0.3), (w * 0.2, w * 0.2), 0.0, WHITE);
                if look == 5 {
                    for i in 0..3 {
                        let i = i as f32;
                        let from = (at.0 + s * w * (0.5 + i * 0.22), at.1 - h * (0.85 - i * 0.25));
                        c.line(&[from, (from.0 + s * 6.0, from.1 - 6.0 + i * 2.0)], 2.4, DARK);
                    }
                }
            }
            2 => c.ellipse(at, (ew * 0.5, eh * 0.55), turn, iris),
            3 => c.curve(at, ew, -eh * 0.55, turn * ew, 4.5, DARK),
            4 => {
                c.ellipse(at, (ew * 0.6, eh * 0.5), turn, iris);
                c.curve((at.0, at.1 - eh * 0.3), ew, -2.0, turn * ew, 4.5, DARK);
            }
            _ => c.curve(at, ew, eh * 0.3, turn * ew, 4.0, DARK),
        }
        let at = (cx + s * (26.0 + off(Part::BrowX) * 3.0), cy - 20.0 + off(Part::BrowY) * 4.0);
        let wide = 14.0 * size(Part::BrowSize);
        let thick = (1.0 + off(Part::BrowHeight) * 0.15) * [5.0, 5.0, 9.0, 6.0, 5.0, 2.6][brow];
        let (bend, lift) = [(-5.0, 0.0), (0.0, 0.0), (-3.0, 0.0), (0.0, -5.0), (-2.0, 5.0), (-4.0, 0.0)][brow];
        c.curve(at, wide, bend, s * (lift - off(Part::BrowTurn) * 1.2), thick, brows);
    }

    // Nose, mouth and mustache.
    let (at, k) = ((cx, cy + 26.0 + off(Part::NoseY) * 4.0), size(Part::NoseSize));
    match style(mii, Part::Nose, &NOSE) {
        0 => c.curve(at, 6.0 * k, 4.0 * k, 0.0, 3.2, darker(skin, 0.7)),
        1 => c.ellipse(at, (9.0 * k, 8.0 * k), 0.0, shade),
        2 => c.line(&[(at.0 + 2.0, at.1 - 18.0 * k), (at.0 + 8.0 * k, at.1), (at.0 - 3.0, at.1 + 2.0)], 3.2, darker(skin, 0.7)),
        3 => c.line(&[(at.0, at.1 - 10.0 * k), (at.0 + 9.0 * k, at.1 + 1.0), (at.0, at.1 + 3.0)], 3.2, darker(skin, 0.7)),
        4 => c.ellipse(at, (15.0 * k, 8.0 * k), 0.0, shade),
        _ => [-1.0, 1.0].into_iter().for_each(|s| c.ellipse((at.0 + s * 5.0 * k, at.1), (2.0 * k, 1.7 * k), 0.0, darker(skin, 0.6))),
    }
    let (at, k) = ((cx, cy + 46.0 + off(Part::MouthY) * 4.0), size(Part::MouthSize));
    let (wide, tall) = (20.0 * k, 9.0 * k * (1.0 + off(Part::MouthHeight) * 0.14));
    let lips = color(mii.get(Part::MouthColor));
    let half = |c: &mut Canvas, (w, h): Spot, color| {
        c.fill([at.0 - w, at.1, at.0 + w, at.1 + h + 1.0], color, |x, y| y >= at.1 && ((x - at.0) / w).powi(2) + ((y - at.1) / h).powi(2) <= 1.0)
    };
    match style(mii, Part::Mouth, &MOUTH) {
        0 => c.curve(at, wide, tall, 0.0, 4.0, darker(lips, 0.7)),
        1 => c.curve(at, wide * 0.8, 0.0, 0.0, 4.0, darker(lips, 0.7)),
        2 => {
            half(&mut c, (wide + 2.5, tall * 1.7 + 2.5), darker(lips, 0.6));
            half(&mut c, (wide, tall * 1.7), WHITE);
        }
        3 => {
            half(&mut c, (wide, tall * 2.0), darker(lips, 0.45));
            c.ellipse((at.0, at.1 + tall * 1.5), (wide * 0.5, tall * 0.4), 0.0, lips);
        }
        4 => c.curve((at.0, at.1 + tall * 0.6), wide * 0.8, -tall * 0.8, 0.0, 4.0, darker(lips, 0.7)),
        5 => c.curve(at, wide * 0.4, tall * 0.5, 0.0, 4.0, darker(lips, 0.7)),
        6 => c.curve(at, wide * 0.8, tall * 0.6, -5.0, 4.0, darker(lips, 0.7)),
        _ => {
            c.ellipse(at, (wide * 0.8, tall * 0.9), 0.0, lips);
            c.curve(at, wide * 0.75, 1.5, 0.0, 2.2, darker(lips, 0.6));
        }
    }
    let (at, k) = ((cx, cy + 36.0 + off(Part::MustacheY) * 4.0), size(Part::MustacheSize));
    match style(mii, Part::Mustache, &MUSTACHE) {
        0 => {}
        1 => [-1.0, 1.0].into_iter().for_each(|s| c.ellipse((at.0 + s * 11.0 * k, at.1), (14.0 * k, 7.0 * k), s * 0.25, beard)),
        2 => c.curve(at, 20.0 * k, -4.0, 0.0, 3.0, beard),
        3 => [-1.0, 1.0].into_iter().for_each(|s| {
            let points = [(0.0, 0.0), (12.0, 4.0), (22.0, 1.0), (25.0, -7.0)].map(|p| (at.0 + s * p.0 * k, at.1 + p.1 * k));
            c.line(&points, 5.0, beard);
        }),
        4 => c.line(&[(at.0 - 5.0 * k, at.1), (at.0 + 5.0 * k, at.1)], 8.0 * k, beard),
        _ => [-1.0, 1.0].into_iter().for_each(|s| {
            c.line(&[(at.0, at.1 - 2.0), (at.0 + s * 18.0 * k, at.1 + 2.0), (at.0 + s * 23.0 * k, at.1 + 18.0 * k)], 6.0 * k, beard);
        }),
    }
    if get(Part::Mole) > 0.0 {
        let at = (cx - 50.0 + get(Part::MoleX) * 6.2, cy - 50.0 + get(Part::MoleY) * 3.6);
        let r = 3.0 * size(Part::MoleSize);
        c.ellipse(at, (r, r), 0.0, DARK);
    }

    hair_in_front(&mut c, cut, hair, (rx, ry), mii.get(Part::HairFlip) != 0);

    let (at, k) = (cy + 6.0 + off(Part::GlassesY) * 4.0, size(Part::GlassesSize));
    let (kind, frame) = (style(mii, Part::Glasses, &GLASS), color(mii.get(Part::GlassesColor)));
    if kind != 0 {
        let (w, h, power) = [(21.0, 21.0, 2), (22.0, 17.0, 6), (25.0, 14.0, 4), (21.0, 13.0, 4), (24.0, 18.0, 4)][kind - 1];
        let (w, h, apart) = (w * k, h * k, 26.0 * k.max(0.8));
        for s in [-1.0, 1.0] {
            let middle = (cx + s * apart, at);
            // A thick ring has nothing open in it.
            c.ring(middle, (w, h), power, if kind == 5 { w.min(h) - 0.1 } else { 3.6 }, if kind == 5 { darker(frame, 0.5) } else { frame });
            c.line(&[(cx + s * (apart + w - 1.0), at - 3.0), (cx + s * rx.max(apart + w), at - 1.0)], 3.4, frame);
        }
        c.line(&[(cx - apart + w - 1.0, at - 2.0), (cx + apart - w + 1.0, at - 2.0)], 3.4, frame);
    }
    c.0
}

fn hair_in_front(c: &mut Canvas, cut: usize, color: Color, (rx, ry): Spot, is_turned: bool) {
    let (cx, cy) = HEAD;
    let turn = if is_turned { -1.0 } else { 1.0 };
    // Everything on the head above a line that the cut decides, in parts of the head's width.
    let mut cap = |more: f32, line: &dyn Fn(f32) -> f32| {
        let (rx, ry) = (rx + more, ry + more);
        c.fill([cx - rx - 1.0, cy - ry - 1.0, cx + rx + 1.0, cy + 60.0], color, |x, y| {
            let (dx, dy) = ((x - cx) / rx, (y - cy) / ry);
            dx * dx + dy * dy <= 1.0 && y < cy + line(dx * turn)
        });
    };
    match cut {
        1 => {}
        2 | 7 | 11 => cap(8.0, &|x| -50.0 + 75.0 * x * x),
        3 => cap(7.0, &|x| if x < -0.35 { -52.0 - 40.0 * (x + 0.35) } else { -52.0 + 22.0 * (x + 0.35) }),
        4 => cap(9.0, &|x| if x.abs() < 0.78 { -32.0 } else { 40.0 }),
        5 => {
            cap(5.0, &|x| -40.0 - 14.0 * ((x * 9.0).sin()).abs());
            for i in -3..=3 {
                let lean = i as f32 * 0.32;
                let from = (cx + lean.sin() * rx * 0.9, cy - lean.cos() * ry * 0.9);
                let to = (cx + lean.sin() * (rx + 26.0), cy - lean.cos() * (ry + 24.0));
                let half = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
                c.line(&[from, half], 22.0, color);
                c.line(&[half, to], 11.0, color);
            }
        }
        6 => cap(6.0, &|x| -46.0 + 30.0 * x * x),
        8 => {
            for i in 0..11 {
                let around = -1.75 + i as f32 * 0.35;
                c.ellipse((cx + around.sin() * (rx + 2.0), cy - 6.0 - around.cos() * (ry - 4.0)), (18.0, 18.0), 0.0, color);
            }
        }
        9 => cap(8.0, &|x| if x.abs() < 0.85 { -26.0 } else { 6.0 }),
        10 => c.fill([cx - 18.0, 20.0, cx + 18.0, cy - 40.0], color, |x, y| (x - cx).abs() < 15.0 && y > cy - ry - 22.0 + ((x - cx) / 5.0).powi(2) && y < cy - 46.0),
        _ => cap(6.0, &|x| -44.0 + 6.0 * (x * 3.0).cos() + if x.abs() > 0.86 { 40.0 } else { 0.0 }),
    }
}

#[test]
fn every_look_can_be_drawn() {
    let usual = Mii::new([1; 16], "x");
    let picture = draw(&usual);
    assert_eq!(picture.dimensions(), (SIZE, SIZE));
    for step in [0u8, 1, 3, 7, 255] {
        draw(&usual.clone().with(&[step; 64]));
    }
    // Every shape can be told from the others.
    let all: [(Part, &[(u8, &str)]); 9] = [
        (Part::Face, &FACE), (Part::Hair, &HAIR), (Part::Eyes, &EYE), (Part::Brows, &BROW), (Part::Nose, &NOSE),
        (Part::Mouth, &MOUTH), (Part::Beard, &BEARD), (Part::Mustache, &MUSTACHE), (Part::Glasses, &GLASS),
    ];
    for (part, shapes) in all {
        let mut seen = std::collections::HashSet::new();
        for &(value, name) in shapes {
            let mut mii = usual.clone();
            mii.set(part, value);
            assert_eq!(mii.get(part), value);
            assert!(seen.insert(draw(&mii).into_raw()), "{part:?} {name}");
        }
    }
}
