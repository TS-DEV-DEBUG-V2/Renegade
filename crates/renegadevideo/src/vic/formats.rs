// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/vic/formats.rs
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

//! How pictures are kept: as three colors side by side, or as brightness with smaller planes for the rest.

use super::colors::Row;
use crate::surface::Loaded;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    /// Four bytes for each pixel, by where red, green, blue and alpha are. Without alpha, everything is covered.
    Rgb([usize; 4], bool),
    /// Brightness and a plane with both colors, where the first is the blue one unless they are swapped.
    Pairs { across: usize, down: usize, is_swapped: bool },
    /// Three planes.
    Planes { across: usize, down: usize },
}

/// A picture to read from.
pub struct Source {
    pub format: Format,
    pub planes: Vec<Loaded>,
}

/// The latest line of each plane, because those with colors are often used twice.
#[derive(Default)]
pub struct Lines([(Option<usize>, Vec<u8>); 3]);

impl Format {
    /// The numbers of the console. `None` for those that nobody was seen using.
    pub fn of(number: u32) -> Option<Format> {
        let shrink = |i: u32| [(1, 1), (2, 1), (1, 2), (2, 2)][i as usize];
        Some(match number {
            // Their names go from the highest byte down.
            31 | 35 => Format::Rgb([0, 1, 2, 3], number == 31),
            32 | 36 => Format::Rgb([2, 1, 0, 3], number == 32),
            33 | 37 => Format::Rgb([1, 2, 3, 0], number == 33),
            34 | 38 => Format::Rgb([3, 2, 1, 0], number == 34),
            61..=68 => {
                let (across, down) = shrink((number - 61) / 2);
                Format::Pairs { across, down, is_swapped: number % 2 == 1 }
            }
            69..=72 => {
                let (across, down) = shrink(number - 69);
                Format::Planes { across, down }
            }
            _ => return None,
        })
    }

    pub fn is_yuv(&self) -> bool {
        !matches!(self, Format::Rgb(..))
    }

    pub fn planes(&self) -> usize {
        match self {
            Format::Rgb(..) => 1,
            Format::Pairs { .. } => 2,
            Format::Planes { .. } => 3,
        }
    }

    /// Bytes for each sample of a plane.
    pub fn plane_bytes(&self, plane: usize) -> usize {
        match self {
            Format::Rgb(..) => 4,
            Format::Pairs { .. } if plane != 0 => 2,
            _ => 1,
        }
    }

    /// How many pixels share a sample of a plane, across and down.
    pub fn shrinks(&self, plane: usize) -> (usize, usize) {
        match *self {
            Format::Pairs { across, down, .. } | Format::Planes { across, down } if plane != 0 => (across, down),
            _ => (1, 1),
        }
    }

    /// Writes the part of a line that belongs into a plane.
    #[inline(always)]
    pub fn pack(&self, plane: usize, line: &Row, out: &mut [u8]) {
        let [a, b, c, alpha] = &line.0;
        let (across, _) = self.shrinks(plane);
        let every = |from: &[i32], out: &mut [u8], step: usize| match (across, step) {
            // With numbers that the compiler knows, it can do many at once.
            (1, 1) => out.iter_mut().zip(from).for_each(|(o, &v)| *o = (v >> 2) as u8),
            (2, 2) => out.chunks_mut(2).zip(from.chunks(2)).for_each(|(o, v)| o[0] = (v[0] >> 2) as u8),
            _ => out.iter_mut().step_by(step).zip(from.iter().step_by(across)).for_each(|(o, &v)| *o = (v >> 2) as u8),
        };
        match *self {
            Format::Rgb(places, has_alpha) => {
                let [red, green, blue, last] = places.map(|p| p as u32 * 8);
                let covers = if has_alpha { 0 } else { 255 };
                for ((((o, &r), &g), &b), &a) in out.chunks_exact_mut(4).zip(a).zip(b).zip(c).zip(alpha) {
                    let byte = |v: i32| (v >> 2) as u32;
                    let all = byte(r) << red | byte(g) << green | byte(b) << blue | (byte(a) | covers) << last;
                    o.copy_from_slice(&all.to_le_bytes());
                }
            }
            _ if plane == 0 => every(a, out, 1),
            Format::Pairs { is_swapped, .. } => {
                every(b, &mut out[is_swapped as usize..], 2);
                every(c, &mut out[!is_swapped as usize..], 2);
            }
            Format::Planes { .. } => every(if plane == 1 { b } else { c }, out, 1),
        }
    }
}

/// Repeats the highest bits, so that white stays white.
#[inline(always)]
fn wide(v: u8) -> i32 {
    (v as i32) << 2 | v as i32 >> 6
}

/// Takes one of every `SIZE` bytes, each for `across` pixels, and those that are nearest if the size changes.
#[inline(always)]
fn take<const SIZE: usize>(line: &[u8], offset: usize, across: usize, from: usize, step: usize, out: &mut [i32]) {
    const ONE: usize = 1 << 16;
    let shift = offset as u32 * 8;
    // Whole numbers that are shifted, because the compiler can do many of those at once.
    let one = |v: &[u8; SIZE]| wide((v.iter().rev().fold(0u32, |all, &v| all << 8 | v as u32) >> shift) as u8);
    let line = line.as_chunks::<SIZE>().0;
    let start = from / ONE;
    if step == ONE && across == 1 {
        out.iter_mut().zip(line.get(start..).unwrap_or_default()).for_each(|(o, v)| *o = one(v));
    } else if step == ONE && across == 2 && start % 2 == 0 {
        let line = line.get(start / 2..).unwrap_or_default();
        let (pairs, rest) = out.as_chunks_mut::<2>();
        pairs.iter_mut().zip(line).for_each(|(o, v)| *o = [one(v); 2]);
        if let (Some(last), Some(v)) = (rest.first_mut(), line.get(pairs.len())) {
            *last = one(v);
        }
    } else {
        out.iter_mut().enumerate().for_each(|(i, o)| *o = line.get((from + i * step + ONE / 2) / ONE / across).map_or(0, one));
    }
}

impl Source {
    /// Fills a line. It starts at `from` and goes on by `step`, both in parts of 65536 of a pixel.
    #[inline(always)]
    pub fn line(&self, y: usize, from: usize, step: usize, out: &mut Row, lines: &mut Lines) {
        const COVERED: i32 = 1023;
        for (plane, (known, line)) in lines.0.iter_mut().enumerate().take(self.planes.len()) {
            let y = y / self.format.shrinks(plane).1;
            if *known != Some(y) {
                line.resize(self.planes[plane].pitch, 0);
                self.planes[plane].line(y, line);
                *known = Some(y);
            }
        }
        let fetch = |plane: usize, offset: usize, size: usize, out: &mut [i32]| {
            let (across, line) = (self.format.shrinks(plane).0, &lines.0[plane].1[..]);
            match size {
                1 => take::<1>(line, offset, across, from, step, out),
                2 => take::<2>(line, offset, across, from, step, out),
                _ => take::<4>(line, offset, across, from, step, out),
            }
        };
        let [a, b, c, alpha] = &mut out.0;
        match self.format {
            Format::Rgb([red, green, blue, last], has_alpha) => {
                [(a, red), (b, green), (c, blue)].into_iter().for_each(|(o, offset)| fetch(0, offset, 4, o));
                if has_alpha { fetch(0, last, 4, alpha) } else { alpha.fill(COVERED) }
            }
            Format::Pairs { is_swapped, .. } => {
                fetch(0, 0, 1, a);
                fetch(1, is_swapped as usize, 2, b);
                fetch(1, !is_swapped as usize, 2, c);
                alpha.fill(COVERED);
            }
            Format::Planes { .. } => {
                fetch(0, 0, 1, a);
                fetch(1, 0, 1, b);
                fetch(2, 0, 1, c);
                alpha.fill(COVERED);
            }
        }
    }
}

#[test]
fn colors_are_at_their_places() {
    let mut line = Row::default();
    line.resize(2);
    line.fill([1023, 4, 8, 12]);
    let mut out = [0; 8];
    for (number, want) in [(31, [1, 2, 3, 255]), (32, [3, 2, 1, 255]), (33, [255, 1, 2, 3]), (34, [255, 3, 2, 1])] {
        Format::of(number).unwrap().pack(0, &line, &mut out);
        assert_eq!(out[4..], want, "{number}");
    }
    let pairs = Format::of(68).unwrap();
    pairs.pack(1, &line, &mut out[..2]);
    assert_eq!((out[..2].to_vec(), pairs.shrinks(1), pairs.shrinks(0)), (vec![2, 3], (2, 2), (1, 1)));
}

#[test]
fn pictures_can_get_larger() {
    let memory = crate::surface::Some8(vec![10, 20, 30, 40, 1, 2, 3, 4].into());
    let plane = |at| crate::surface::Surface { at, pitch: 4, height: 1, kind: crate::surface::Kind::Lines };
    let planes = [0, 4].map(|at| plane(at).load(&memory).unwrap()).into();
    let source = Source { format: Format::of(68).unwrap(), planes };
    let (mut out, mut lines) = (Row::default(), Lines::default());
    out.resize(4);
    source.line(0, 0, 1 << 16, &mut out, &mut lines);
    assert_eq!((out.0[0].clone(), out.0[1].clone()), (vec![40, 80, 120, 160], vec![4, 4, 12, 12]));
    source.line(0, 1 << 16, 1 << 15, &mut out, &mut lines);
    assert_eq!((out.0[0].clone(), out.0[2].clone()), (vec![80, 120, 120, 160], vec![8, 16, 16, 16]));
}
