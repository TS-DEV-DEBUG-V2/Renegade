// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/planes.rs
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

//! A decoded picture: a plane for the brightness, and two of half the size for colors.

/// Samples as decoders give them.
#[derive(Clone, Copy)]
pub enum Samples<'a> {
    Bytes(&'a [u8]),
    /// With this many bits that count.
    Words(&'a [u16], u32),
}

#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub samples: Samples<'a>,
    /// Samples from line to line.
    pub stride: usize,
}

pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    pub planes: [Plane<'a>; 3],
    /// Two bytes for each sample, with the value in the highest bits.
    pub is_deep: bool,
}

impl Plane<'_> {
    /// Writes a line, where each sample is `step` samples behind the one before. What the plane does not have stays zero.
    fn line(&self, y: usize, count: usize, step: usize, is_deep: bool, out: &mut [u8]) {
        let from = y * self.stride..y * self.stride + count;
        match (self.samples, is_deep) {
            (Samples::Bytes(all), false) => {
                let line = all.get(from).unwrap_or_default();
                if step == 1 {
                    out[..line.len()].copy_from_slice(line);
                } else {
                    out.iter_mut().step_by(step).zip(line).for_each(|(o, &v)| *o = v);
                }
            }
            (Samples::Words(all, bits), false) => {
                let line = all.get(from).unwrap_or_default();
                let shift = bits.saturating_sub(8);
                out.iter_mut().step_by(step).zip(line).for_each(|(o, &v)| *o = (v >> shift) as u8);
            }
            (Samples::Words(all, bits), true) => {
                let line = all.get(from).unwrap_or_default();
                let shift = 16u32.saturating_sub(bits);
                out.chunks_mut(2 * step).zip(line).for_each(|(o, &v)| o[..2].copy_from_slice(&(v << shift).to_le_bytes()));
            }
            (Samples::Bytes(all), true) => {
                let line = all.get(from).unwrap_or_default();
                out.chunks_mut(2 * step).zip(line).for_each(|(o, &v)| o[..2].copy_from_slice(&[0, v]));
            }
        }
    }
}

impl Picture<'_> {
    fn sample_size(&self) -> usize {
        1 + self.is_deep as usize
    }

    /// Bytes in a line of either plane in memory.
    pub fn line_size(&self) -> usize {
        self.width.next_multiple_of(2) * self.sample_size()
    }

    pub fn luma(&self, y: usize, out: &mut [u8]) {
        self.planes[0].line(y, self.width, 1, self.is_deep, out);
    }

    /// Both colors, one after the other for each sample.
    pub fn chroma(&self, y: usize, out: &mut [u8]) {
        let count = self.width.div_ceil(2);
        self.planes[1].line(y, count, 2, self.is_deep, out);
        self.planes[2].line(y, count, 2, self.is_deep, &mut out[self.sample_size()..]);
    }
}

#[test]
fn lines_are_put_together() {
    let bytes = |samples| Plane { samples: Samples::Bytes(samples), stride: 4 };
    let planes = [bytes(&[1, 2, 3, 0, 4, 5, 6, 0]), bytes(&[7, 8]), bytes(&[9, 10])];
    let mut picture = Picture { width: 3, height: 2, planes, is_deep: false };
    let (mut luma, mut chroma) = ([0; 4], [0; 4]);
    picture.luma(1, &mut luma);
    picture.chroma(0, &mut chroma);
    assert_eq!((luma, chroma, picture.line_size()), ([4, 5, 6, 0], [7, 9, 8, 10], 4));
    let deep = |samples| Plane { samples: Samples::Words(samples, 10), stride: 1 };
    picture = Picture { width: 1, height: 1, planes: [deep(&[1023]), deep(&[1]), deep(&[512])], is_deep: true };
    picture.chroma(0, &mut chroma);
    assert_eq!((chroma, picture.line_size()), ([0x40, 0, 0, 0x80], 4));
    picture.is_deep = false;
    picture.luma(0, &mut luma);
    assert_eq!(luma[0], 255);
}
