// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/etc2.rs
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

//! Decodes ETC2 and EAC textures, which the console's GPU reads and desktop GPUs do not. Follows the Khronos data format
//! specification.

/// What a block has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Color,
    /// Pixels are there or not.
    Holes,
    /// With alpha in a block of its own.
    Alpha,
    /// One or two numbers of 11 bits, with or without signs.
    Numbers { two: bool, signed: bool },
}

const SIDE: usize = 4;
type Color = [i32; 3];

impl Kind {
    /// How many bytes a block has.
    pub fn block(self) -> usize {
        if matches!(self, Kind::Alpha | Kind::Numbers { two: true, .. }) { 16 } else { 8 }
    }

    /// How many bytes a pixel has afterwards: 8 bits for each of four parts of a color, or 16 for each number.
    pub fn pixel(self) -> usize {
        if matches!(self, Kind::Numbers { two: false, .. }) { 2 } else { 4 }
    }
}

const SHADES: [[i32; 2]; 8] = [[2, 8], [5, 17], [9, 29], [13, 42], [18, 60], [24, 80], [33, 106], [47, 183]];
const DISTANCES: [i32; 8] = [3, 6, 11, 16, 23, 32, 41, 64];
const STEPS: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14], [-3, -7, -10, -13, 2, 6, 9, 12], [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12], [-3, -6, -8, -12, 2, 5, 7, 11], [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10], [-3, -5, -8, -11, 2, 4, 7, 10], [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9], [-2, -4, -8, -10, 1, 3, 7, 9], [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9], [-1, -2, -3, -10, 0, 1, 2, 9], [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

fn bits(block: u64, from: u32, count: u32) -> i32 {
    (block >> from & ((1 << count) - 1)) as i32
}

/// Repeats the upper bits below, so that the most is 255.
fn wide(v: i32, bits: u32) -> i32 {
    (v << (8 - bits) | v >> (2 * bits - 8)) & 255
}

fn shifted(c: Color, by: i32) -> Color {
    c.map(|v| (v + by).clamp(0, 255))
}

fn solid([r, g, b]: Color) -> [u8; 4] {
    [r as u8, g as u8, b as u8, 255]
}

/// Which of the four colors a pixel has. They go down first, and then to the right.
fn pick(block: u64, x: usize, y: usize) -> usize {
    let i = x * SIDE + y;
    ((block >> (16 + i) & 1) << 1 | block >> i & 1) as usize
}

fn color_block(block: u64, can_have_holes: bool) -> [[u8; 4]; SIDE * SIDE] {
    let marked = bits(block, 33, 1) != 0;
    let has_holes = can_have_holes && !marked;
    let mut out = [[0; 4]; SIDE * SIDE];
    let mut fill = |color: &dyn Fn(usize, usize) -> [u8; 4]| {
        out.iter_mut().enumerate().for_each(|(i, pixel)| *pixel = color(i % SIDE, i / SIDE));
    };
    let four = |colors: [Color; 4]| {
        let mut colors = colors.map(solid);
        if has_holes {
            colors[2] = [0; 4];
        }
        move |x: usize, y: usize| colors[pick(block, x, y)]
    };
    let two = if can_have_holes || marked {
        let first: Color = [59, 51, 43].map(|at| bits(block, at, 5));
        let change: Color = [56, 48, 40].map(|at| bits(block, at, 3) << 29 >> 29);
        let second: Color = std::array::from_fn(|i| first[i] + change[i]);
        // Sums that do not fit stand for other ways to read the block.
        match second.iter().position(|v| !(0..32).contains(v)) {
            Some(0) => {
                let a = [bits(block, 59, 2) << 2 | bits(block, 56, 2), bits(block, 52, 4), bits(block, 48, 4)].map(|v| wide(v, 4));
                let b = [44, 40, 36].map(|at| wide(bits(block, at, 4), 4));
                let far = DISTANCES[(bits(block, 34, 2) << 1 | bits(block, 32, 1)) as usize];
                fill(&four([a, shifted(b, far), b, shifted(b, -far)]));
                return out;
            }
            Some(1) => {
                let green = bits(block, 56, 3) << 1 | bits(block, 52, 1);
                let blue = bits(block, 51, 1) << 3 | bits(block, 47, 3);
                let a = [bits(block, 59, 4), green, blue];
                let b = [43, 39, 35].map(|at| bits(block, at, 4));
                // The order of the two colors is the last bit.
                let far = DISTANCES[(bits(block, 34, 1) << 2 | bits(block, 32, 1) << 1 | (a >= b) as i32) as usize];
                let (a, b) = (a.map(|v| wide(v, 4)), b.map(|v| wide(v, 4)));
                fill(&four([shifted(a, far), shifted(a, -far), shifted(b, far), shifted(b, -far)]));
                return out;
            }
            Some(_) => {
                let blue = bits(block, 48, 1) << 5 | bits(block, 43, 2) << 3 | bits(block, 39, 3);
                let read = |r, g, b| [wide(r, 6), wide(g, 7), wide(b, 6)];
                let here = read(bits(block, 57, 6), bits(block, 56, 1) << 6 | bits(block, 49, 6), blue);
                let right = read(bits(block, 34, 5) << 1 | bits(block, 32, 1), bits(block, 25, 7), bits(block, 19, 6));
                let down = read(bits(block, 13, 6), bits(block, 6, 7), bits(block, 0, 6));
                fill(&|x, y| {
                    let at = |i: usize| x as i32 * (right[i] - here[i]) + y as i32 * (down[i] - here[i]) + 4 * here[i] + 2;
                    solid(std::array::from_fn(|i| (at(i) >> 2).clamp(0, 255)))
                });
                return out;
            }
            None => [first, second].map(|c| c.map(|v| wide(v, 5))),
        }
    } else {
        [60, 56].map(|from| [0, 8, 16].map(|down| wide(bits(block, from - down, 4), 4)))
    };
    let lies = bits(block, 32, 1) != 0;
    let half = |i: usize| {
        let [near, far] = SHADES[bits(block, [37, 34][i], 3) as usize];
        let near = if has_holes { 0 } else { near };
        four([shifted(two[i], near), shifted(two[i], far), shifted(two[i], -near), shifted(two[i], -far)])
    };
    let halves = [half(0), half(1)];
    fill(&|x, y| halves[(if lies { y } else { x } >= SIDE / 2) as usize](x, y));
    out
}

/// By how much a pixel differs from the block's number, and what that is multiplied with.
fn step(block: u64, x: usize, y: usize) -> (i32, i32) {
    let which = bits(block, 45 - 3 * (x * SIDE + y) as u32, 3);
    (STEPS[bits(block, 48, 4) as usize][which as usize], bits(block, 52, 4))
}

fn alpha(block: u64, x: usize, y: usize) -> u8 {
    let (step, times) = step(block, x, y);
    (bits(block, 56, 8) + step * times).clamp(0, 255) as u8
}

/// A number of 11 bits as one of 16.
fn number(block: u64, x: usize, y: usize, signed: bool) -> [u8; 2] {
    let (step, times) = step(block, x, y);
    let change = if times == 0 { step } else { step * times * 8 };
    if signed {
        let base = (bits(block, 56, 8) as i8).max(-127) as i32;
        let v = (base * 8 + change).clamp(-1023, 1023);
        let size = v.abs();
        return (((size << 5 | size >> 5) * v.signum()) as i16).to_le_bytes();
    }
    let v = (bits(block, 56, 8) * 8 + 4 + change).clamp(0, 2047);
    ((v << 5 | v >> 6) as u16).to_le_bytes()
}

/// Decodes blocks that follow each other in rows.
pub fn decode(data: &[u8], width: usize, height: usize, kind: Kind) -> Vec<u8> {
    let (size, across) = (kind.pixel(), width.div_ceil(SIDE));
    let mut out = vec![0; width * height * size];
    for (i, block) in data.chunks_exact(kind.block()).take(across * height.div_ceil(SIDE)).enumerate() {
        let (left, top) = (i % across * SIDE, i / across * SIDE);
        let word = |at: usize| u64::from_be_bytes(std::array::from_fn(|b| block[at + b]));
        let colors = match kind {
            Kind::Color | Kind::Holes => color_block(word(0), kind == Kind::Holes),
            Kind::Alpha => color_block(word(8), false),
            Kind::Numbers { .. } => Default::default(),
        };
        for y in 0..SIDE.min(height - top) {
            for x in 0..SIDE.min(width - left) {
                let mut pixel = colors[y * SIDE + x];
                match kind {
                    Kind::Alpha => pixel[3] = alpha(word(0), x, y),
                    Kind::Numbers { two, signed } => {
                        pixel[..2].copy_from_slice(&number(word(0), x, y, signed));
                        if two {
                            pixel[2..].copy_from_slice(&number(word(8), x, y, signed));
                        }
                    }
                    _ => {}
                }
                let at = ((top + y) * width + left + x) * size;
                out[at..at + size].copy_from_slice(&pixel[..size]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(block: u64, kind: Kind) -> Vec<[u8; 4]> {
        decode(&block.to_be_bytes(), 4, 4, kind).chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()
    }

    #[test]
    fn two_halves_with_shades() {
        // Each half has 4 bits for each part. The first pixel is a bit darker, and the one below it much lighter.
        let block = 0x8f_08_80_00_u64 << 32 | 1 << 16 | 1 << 1;
        let all = one(block, Kind::Color);
        assert_eq!((all[0], all[4], all[8]), ([134, 0, 134, 255], [144, 8, 144, 255], [138, 2, 138, 255]));
        assert_eq!((all[1], all[2]), ([138, 2, 138, 255], [255, 138, 2, 255]));
        // The same halves above each other.
        let lying = one(block | 1 << 32, Kind::Color);
        assert_eq!((lying[3], lying[8]), ([138, 2, 138, 255], [255, 138, 2, 255]));
    }

    #[test]
    fn a_change_from_one_half_to_the_other() {
        // 16 and 16 - 4 of 31, 0 and 3, and 31 and 31.
        let block = 16u64 << 59 | 4 << 56 | 3 << 48 | 31 << 43 | 1 << 33;
        let all = one(block, Kind::Color);
        assert_eq!((all[0], all[3]), ([134, 2, 255, 255], [101, 26, 255, 255]));
        // Without its mark, the third color is a hole, and the first one has no shade.
        let holes = one(block & !(1 << 33) | 1 << 16, Kind::Holes);
        assert_eq!((holes[0], holes[4]), ([0; 4], [132, 0, 255, 255]));
    }

    #[test]
    fn sums_that_do_not_fit() {
        // Red below 0: one color, and another with a distance of 11.
        let block = 0x04_ff_80_82_u64 << 32 | 4 << 32 | 1;
        let all = one(block, Kind::Color);
        assert_eq!(all[4], [0, 255, 255, 255], "{all:?}");
        assert_eq!(all[0], [147, 11, 147, 255]);
        // Blue below 0: a slope from black to red on the right, and to green further down.
        let slope = 4u64 << 40 | 1 << 33 | 31 << 34 | 1 << 32 | 127 << 6;
        let all = one(slope, Kind::Color);
        assert_eq!((all[0], all[2], all[12], all[15]), ([0, 0, 0, 255], [128, 0, 0, 255], [0, 191, 0, 255], [191, 191, 0, 255]));
    }

    #[test]
    fn numbers_reach_both_ends() {
        let kind = |signed| Kind::Numbers { two: false, signed };
        let first = |block: u64, signed| {
            let out = decode(&block.to_be_bytes(), 1, 1, kind(signed));
            [out[0], out[1]]
        };
        // The fourth step of the first list is -15, and the last one 14.
        assert_eq!(u16::from_le_bytes(first(0xff_f0 << 48 | 7 << 45, false)), 0xffff);
        assert_eq!(u16::from_le_bytes(first(0x00_f0 << 48 | 3 << 45, false)), 0);
        assert_eq!(i16::from_le_bytes(first(0x7f_f0 << 48 | 7 << 45, true)), 0x7fff);
        assert_eq!(i16::from_le_bytes(first(0x80_f0 << 48 | 3 << 45, true)), -0x7fff);
        // 100 and twice 5 more.
        assert_eq!(alpha(0x64_20 << 48 | 5 << 45, 0, 0), 110);
    }

    #[test]
    fn edges_cut_blocks() {
        let data = [0xff; 16 * 4];
        assert_eq!(decode(&data, 5, 6, Kind::Alpha).len(), 5 * 6 * 4);
        assert_eq!(decode(&data[..10], 5, 6, Kind::Numbers { two: true, signed: false }), [0; 5 * 6 * 4]);
    }
}
