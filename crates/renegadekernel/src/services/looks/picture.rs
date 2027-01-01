// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/picture.rs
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


//! Pictures for parts of faces. What is in them is a layer and not a color, as each player has own colors.

/// A bit of a picture: the strength of up to four layers.
pub type Dot = [f32; 4];

pub struct Picture {
    pub side: usize,
    /// How many of the four are written.
    layers: usize,
    dots: Vec<[u8; 4]>,
}

impl Picture {
    /// From what is at each place, from -1 to 1 to the right and down. The last of four layers says how much of it is
    /// seen. Where there is nothing, the others are as in `empty`, so that edges do not become dark.
    pub fn new(side: usize, layers: usize, empty: Dot, at: impl Fn(f32, f32) -> Option<Dot>) -> Picture {
        const STEPS: usize = 4;
        let place = |i: usize, step: usize| (i as f32 + (step as f32 + 0.5) / STEPS as f32) / side as f32 * 2.0 - 1.0;
        // Most places are the same as all around them, and only edges need a closer look.
        let wide = side + 1;
        let corner = |i: usize| i as f32 / side as f32 * 2.0 - 1.0 + 1e-4;
        let corners: Vec<_> = (0..wide * wide).map(|i| at(corner(i % wide), corner(i / wide))).collect();
        let dots = (0..side * side).map(|i| {
            let (x, y) = (i % side, i / side);
            let first = corners[y * wide + x];
            let around = [corners[y * wide + x + 1], corners[(y + 1) * wide + x], corners[(y + 1) * wide + x + 1]];
            if around == [first; 3] {
                return first.filter(|dot| dot[3] > 0.0).unwrap_or(empty).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            let hits = (0..STEPS * STEPS).filter_map(|s| at(place(x, s % STEPS), place(y, s / STEPS)));
            let (sum, seen) = hits.fold(([0.0; 4], 0.0), |(sum, seen): (Dot, f32), dot| {
                (std::array::from_fn(|i| sum[i] + dot[i] * if i < 3 { dot[3] } else { 1.0 }), seen + dot[3])
            });
            let part = if seen > 0.0 { std::array::from_fn(|i| if i < 3 { sum[i] / seen } else { sum[i] / (STEPS * STEPS) as f32 }) } else { empty };
            part.map(|v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        });
        Picture { side, layers, dots: dots.collect() }
    }

    /// With only one layer, which is how much is seen.
    pub fn shade(side: usize, at: impl Fn(f32, f32) -> f32) -> Picture {
        let mut picture = Picture::new(side, 1, [0.0; 4], |x, y| Some([0.0, 0.0, 0.0, at(x, y).clamp(0.0, 1.0)]));
        picture.dots.iter_mut().for_each(|d| *d = [d[3]; 4]);
        picture
    }

    /// With two: how bright it is, and how much is seen.
    pub fn shade_and_light(side: usize, at: impl Fn(f32, f32) -> Option<(f32, f32)>) -> Picture {
        let mut picture = Picture::new(side, 2, [1.0, 1.0, 1.0, 0.0], |x, y| at(x, y).map(|(seen, light)| [light, light, light, seen]));
        picture.dots.iter_mut().for_each(|d| *d = [d[0], d[3], d[3], d[3]]);
        picture
    }

    /// With left and right the other way round.
    pub fn mirrored(mut self) -> Picture {
        self.dots.chunks_exact_mut(self.side).for_each(<[_]>::reverse);
        self
    }

    /// What is at a place, from 0 to 1 to the right and down, between the pixels around it.
    pub fn sample(&self, u: f32, v: f32) -> Dot {
        let place = |at: f32| (at * self.side as f32 - 0.5).clamp(0.0, self.side as f32 - 1.0);
        let (x, y) = (place(u), place(v));
        let (left, top) = (x as usize, y as usize);
        let (right, low) = ((left + 1).min(self.side - 1), (top + 1).min(self.side - 1));
        let (x, y) = (x.fract(), y.fract());
        std::array::from_fn(|i| {
            let dot = |x: usize, y: usize| self.dots[y * self.side + x][i] as f32 / 255.0;
            (dot(left, top) * (1.0 - x) + dot(right, top) * x) * (1.0 - y) + (dot(left, low) * (1.0 - x) + dot(right, low) * x) * y
        })
    }

    /// The number that games know this kind by.
    pub fn format(&self) -> u32 {
        match self.layers {
            1 => 0,
            2 => 1,
            _ => 2,
        }
    }

    /// In the order of the console's graphics processor: in blocks that are 64 bytes wide and, as no picture here is
    /// larger than 128, as high as the picture.
    pub fn blocks(&self) -> Vec<u8> {
        let wide = (self.side * self.layers).next_multiple_of(64);
        let mut out = vec![0; wide * self.side];
        for (i, dot) in self.dots.iter().enumerate() {
            let (x, y) = (i % self.side * self.layers, i / self.side);
            for (layer, &value) in dot[..self.layers].iter().enumerate() {
                let x = x + layer;
                let inside = (x % 64 / 32) << 8 | (y % 8 / 2) << 6 | (x % 32 / 16) << 5 | (y % 2) << 4 | x % 16;
                out[x / 64 * 64 * self.side + y / 8 * 512 + inside] = value;
            }
        }
        out
    }
}

/// How far a place is from a line through some points.
pub fn distance(x: f32, y: f32, points: &[(f32, f32)]) -> f32 {
    let each = points.windows(2).map(|pair| {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let (dx, dy) = (bx - ax, by - ay);
        let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
        (x - ax - dx * along).hypot(y - ay - dy * along)
    });
    each.fold(f32::MAX, f32::min)
}

/// Whether a place is inside of an ellipse.
pub fn is_in(x: f32, y: f32, middle: (f32, f32), radii: (f32, f32)) -> bool {
    ((x - middle.0) / radii.0).powi(2) + ((y - middle.1) / radii.1).powi(2) <= 1.0
}

/// A curve from one side to the other, whose middle is lower by `bend`.
pub fn bow(middle: (f32, f32), half: f32, bend: f32, tilt: f32) -> [(f32, f32); 9] {
    std::array::from_fn(|i| {
        let t = i as f32 / 4.0 - 1.0;
        (middle.0 + t * half, middle.1 + bend * (1.0 - t * t) + t * tilt)
    })
}

#[test]
fn all_bytes_have_their_own_place() {
    for (side, layers) in [(64, 1), (128, 1), (64, 4), (128, 4), (64, 2)] {
        let picture = Picture { side, layers, dots: vec![[255; 4]; side * side] };
        assert!(picture.blocks().iter().all(|&b| b == 255));
    }
}
