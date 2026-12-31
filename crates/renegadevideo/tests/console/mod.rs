// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/tests/console/mod.rs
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

//! What the driver of a console does with films, for tests: it takes them apart and hands them to the hardware.
//! The films are test patterns that were made with ffmpeg.

#![allow(dead_code)]

use std::sync::Mutex;

use renegadevideo::surface::{Kind, Surface};
use renegadevideo::{Memory, Nvdec};

pub const PITCH: usize = 192;
pub const WIDTH: usize = 176;
pub const HEIGHT: usize = 144;

const SETUP: u64 = 0x1_0000;
const TABLES: u64 = 0x2_0000;
const STREAM: u64 = 0x10_0000;
const SURFACES: u64 = 0x20_0000;
const SURFACE: u64 = 0x4_0000;

pub struct Console {
    memory: Ram,
    decoder: Nvdec,
}

struct Ram(Mutex<Vec<u8>>);

impl Memory for Ram {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.0.lock().unwrap().get(at as usize..at as usize + out.len()).map(|d| out.copy_from_slice(d)).is_some()
    }

    fn write(&self, at: u64, data: &[u8]) -> bool {
        self.0.lock().unwrap().get_mut(at as usize..at as usize + data.len()).map(|d| d.copy_from_slice(data)).is_some()
    }
}

/// A structure to fill in.
pub struct Setup(pub Vec<u8>);

impl Setup {
    pub fn new() -> Setup {
        Setup(vec![0; 0x400])
    }

    pub fn u8(&mut self, at: usize, value: u8) {
        self.0[at] = value;
    }

    pub fn u16(&mut self, at: usize, value: u16) {
        self.0[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    pub fn u32(&mut self, at: usize, value: u32) {
        self.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Values and how many bits each has, from the lowest on.
    pub fn parts(&mut self, at: usize, parts: &[(u32, u32)]) {
        let (word, bits) = parts.iter().fold((0u64, 0), |(w, at), &(v, bits)| (w | ((v as u64) & ((1 << bits) - 1)) << at, at + bits));
        assert!(bits <= 32);
        self.u32(at, word as u32);
    }
}

impl Console {
    pub fn new() -> Console {
        Console { memory: Ram(vec![0; 0x60_0000].into()), decoder: Nvdec::default() }
    }

    /// Decodes one picture. `tables` have the registers that point to them, and `surfaces` which one each place is.
    pub fn decode(&mut self, kind: u32, setup: &Setup, stream: &[u8], tables: &[(u32, Vec<u8>)], surfaces: &[(usize, usize)]) {
        assert!(self.memory.write(SETUP, &setup.0) && self.memory.write(STREAM, stream));
        let mut registers = vec![(0x200, kind), (0x404, (SETUP >> 8) as u32), (0x408, (STREAM >> 8) as u32)];
        for (i, (register, data)) in tables.iter().enumerate() {
            let at = TABLES + i as u64 * 0x1_0000;
            assert!(self.memory.write(at, data));
            registers.push((*register, (at >> 8) as u32));
        }
        for &(place, surface) in surfaces {
            let at = SURFACES + surface as u64 * SURFACE;
            registers.push((0x430 + place as u32 * 4, (at >> 8) as u32));
            registers.push((0x474 + place as u32 * 4, ((at + SURFACE / 2) >> 8) as u32));
        }
        registers.push((0x300, 0x100));
        const TO_WINDOW: u32 = 1 << 28 | 0x10 << 16 | 2;
        let words: Vec<u32> = registers.iter().flat_map(|&(method, value)| [TO_WINDOW, method / 4, value]).collect();
        self.decoder.run(&words, &self.memory).unwrap();
    }

    /// A surface must have these planes.
    #[track_caller]
    pub fn check(&self, surface: usize, planes: [&[u8]; 3], strides: [usize; 3], name: &str) {
        self.check_deep(surface, planes, strides, 1, name);
    }

    /// The same with bytes for each sample, where the value is in the highest bits.
    #[track_caller]
    pub fn check_deep(&self, surface: usize, planes: [&[u8]; 3], strides: [usize; 3], bytes: usize, name: &str) {
        let at = SURFACES + surface as u64 * SURFACE;
        let plane = |at, height| Surface { at, pitch: PITCH * bytes, height, kind: Kind::Blocks(1) }.read(&self.memory).unwrap();
        let (luma, chroma) = (plane(at, HEIGHT), plane(at + SURFACE / 2, HEIGHT / 2));
        for y in 0..HEIGHT {
            let (is, want) = (&luma[y * PITCH * bytes..][..WIDTH * bytes], &planes[0][y * strides[0]..][..WIDTH * bytes]);
            assert!(is == want, "{name}: line {y} is\n{is:?}\ninstead of\n{want:?}");
        }
        for (i, y) in (0..HEIGHT / 2 * 2).map(|i| (i % 2, i / 2)) {
            let line = &chroma[y * PITCH * bytes..][..WIDTH * bytes];
            let is: Vec<u8> = line.chunks(bytes).skip(i).step_by(2).flatten().copied().collect();
            assert!(is == planes[1 + i][y * strides[1 + i]..][..WIDTH / 2 * bytes], "{name}: color {i} in line {y}");
        }
    }
}

/// The units of a stream with their start codes taken off.
pub fn units(stream: &[u8]) -> Vec<&[u8]> {
    let starts: Vec<usize> = stream.windows(3).enumerate().filter(|(_, w)| *w == [0, 0, 1]).map(|(i, _)| i + 3).collect();
    let end = |i: usize| starts.get(i + 1).map_or(stream.len(), |&next| next - 3);
    let trim = |unit: &[u8]| unit.iter().rposition(|&b| b != 0).map_or(0, |last| last + 1);
    (0..starts.len()).map(|i| &stream[starts[i]..end(i)]).map(|u| &u[..trim(u)]).collect()
}

pub fn join<'a>(units: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    units.into_iter().flat_map(|u| [0u8, 0, 1].into_iter().chain(u.iter().copied())).collect()
}

/// The frames in the simple files that VP8 and VP9 are kept in.
pub fn frames(file: &[u8]) -> Vec<&[u8]> {
    let mut rest = &file[32..];
    let mut all = Vec::new();
    while rest.len() >= 12 {
        let size = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
        all.push(&rest[12..12 + size]);
        rest = &rest[12 + size..];
    }
    all
}
