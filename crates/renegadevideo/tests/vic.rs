// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/tests/vic.rs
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

//! The converter with a structure as programs write it: a film's picture becomes one that can be shown.

use std::sync::Mutex;

use renegadevideo::surface::{Kind, Surface};
use renegadevideo::{Memory, Vic};

struct Ram(Mutex<Vec<u8>>);

impl Memory for Ram {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.0.lock().unwrap().get(at as usize..at as usize + out.len()).map(|d| out.copy_from_slice(d)).is_some()
    }

    fn write(&self, at: u64, data: &[u8]) -> bool {
        self.0.lock().unwrap().get_mut(at as usize..at as usize + data.len()).map(|d| d.copy_from_slice(data)).is_some()
    }
}

const CONFIG: u64 = 0x1000;
const LUMA: u64 = 0x1_0000;
const CHROMA: u64 = 0x40_0000;
const OUTPUT: u64 = 0x80_0000;

struct Config(Vec<u8>);

impl Config {
    fn put(&mut self, at: usize, data: &[u8]) {
        self.0[at..at + data.len()].copy_from_slice(data);
    }

    fn u32(&mut self, at: usize, value: u32) {
        self.put(at, &value.to_le_bytes());
    }

    /// Format, kind of blocks and their height, then width and height of both kinds of planes.
    fn surface(&mut self, at: usize, format: u32, block: Option<u32>, size: (u32, u32), color: (u32, u32)) {
        let blocks = block.map_or(0, |b| 1 << 11 | b << 15);
        self.u32(at, format | blocks);
        let both = |(w, h): (u32, u32)| (w - 1) | (h - 1) << 14;
        self.u32(at + 4, both(size));
        self.u32(at + 8, both(size));
        self.u32(at + 12, both(color));
    }
}

fn run(memory: &Ram, config: &Config) {
    assert!(memory.write(CONFIG, &config.0));
    let registers = [(0x400, LUMA), (0x404, CHROMA), (0x708, CONFIG), (0x720, OUTPUT)].map(|(m, at)| (m, (at >> 8) as u32));
    let all = registers.into_iter().chain([(0x300, 0x100)]);
    let words: Vec<u32> = all.flat_map(|(m, v)| [1 << 28 | 0x10 << 16 | 2, m / 4, v]).collect();
    Vic::default().run(&words, memory).unwrap();
}

/// A film of one size that becomes a picture of another.
fn config(size: (u32, u32), to: (u32, u32)) -> Config {
    let mut c = Config(vec![0; 0x610]);
    // All of it, with a red background that covers everything.
    c.put(0x10, &(0xfffffu64 << 6).to_le_bytes());
    [0, to.0 as u16 - 1, 0, to.1 as u16 - 1].iter().enumerate().for_each(|(i, v)| c.put(0x18 + i * 2, &v.to_le_bytes()));
    c.surface(0x20, 31, Some(4), to, to);
    const SLOT: usize = 0x90;
    c.u32(SLOT, 1);
    [0, (size.0 - 1) << 16, 0, (size.1 - 1) << 16].iter().enumerate().for_each(|(i, &v)| c.u32(SLOT + 0x20 + i * 4, v));
    [0, to.0 as u16 - 1, 0, to.1 as u16 - 1].iter().enumerate().for_each(|(i, v)| c.put(SLOT + 0x30 + i * 2, &v.to_le_bytes()));
    c.surface(SLOT + 0x40, 68, Some(1), size, (size.0 / 2, size.1 / 2));
    c
}

/// White on the left, and red on the right.
fn film(memory: &Ram, (width, height): (usize, usize)) {
    let pitch = width.next_multiple_of(64);
    let luma = Surface { at: LUMA, pitch, height, kind: Kind::Blocks(1) };
    luma.write(memory, width, |_, l| l.iter_mut().enumerate().for_each(|(x, v)| *v = if x < width / 2 { 235 } else { 63 })).unwrap();
    let chroma = Surface { at: CHROMA, pitch, height: height / 2, kind: Kind::Blocks(1) };
    chroma
        .write(memory, width, |_, l| {
            let colors = |x: usize| if x < width / 4 { [128, 128] } else { [102, 240] };
            l.chunks_mut(2).enumerate().for_each(|(x, v)| v.copy_from_slice(&colors(x)));
        })
        .unwrap();
}

fn pixel(memory: &Ram, (width, height): (usize, usize), x: usize, y: usize) -> [u8; 4] {
    let pitch = (width * 4).next_multiple_of(64);
    let lines = Surface { at: OUTPUT, pitch, height, kind: Kind::Blocks(4) }.read(memory).unwrap();
    lines[y * pitch + x * 4..][..4].try_into().unwrap()
}

fn is_near(is: [u8; 4], want: [u8; 4]) -> bool {
    is.iter().zip(want).all(|(&a, b)| a.abs_diff(b) < 5)
}

#[test]
fn a_film_gets_colors() {
    let memory = Ram(vec![0; 0x100_0000].into());
    film(&memory, (320, 180));
    for size in [(320u32, 180u32), (640, 360), (161, 91)] {
        run(&memory, &config((320, 180), size));
        let at = |x, y| pixel(&memory, (size.0 as usize, size.1 as usize), x as usize, y as usize);
        for y in [0, size.1 / 2, size.1 - 1] {
            assert!(is_near(at(2, y), [255; 4]), "{size:?}: {:?}", at(2, y));
            assert!(is_near(at(size.0 - 2, y), [255, 0, 0, 255]), "{size:?}: {:?}", at(size.0 - 2, y));
        }
    }
}

#[test]
fn what_is_not_covered_is_the_background() {
    let memory = Ram(vec![0; 0x100_0000].into());
    film(&memory, (320, 180));
    let mut config = config((320, 180), (640, 360));
    // Only the middle, and blue around it.
    config.put(0x10, &((0x3ffu64 | 0x3ff << 30) << 6).to_le_bytes());
    [160u16, 479, 90, 269].iter().enumerate().for_each(|(i, v)| config.put(0x90 + 0x30 + i * 2, &v.to_le_bytes()));
    run(&memory, &config);
    let at = |x, y| pixel(&memory, (640, 360), x, y);
    assert!([(0, 0), (159, 180), (480, 180), (320, 89), (320, 270)].iter().all(|&(x, y)| at(x, y) == [0, 0, 255, 255]));
    assert!(is_near(at(160, 90), [255; 4]) && is_near(at(479, 269), [255, 0, 0, 255]));
}

/// How long a picture takes: `cargo test --release -p renegadevideo --test vic -- --ignored --nocapture`.
#[test]
#[ignore = "measures time"]
fn speed() {
    let memory = Ram(vec![0; 0x400_0000].into());
    film(&memory, (1920, 1080 / 2 * 2));
    let config = config((1920, 1080), (1920, 1080));
    let start = std::time::Instant::now();
    const TIMES: u32 = 40;
    (0..TIMES).for_each(|_| run(&memory, &config));
    println!("{:?} for each picture", start.elapsed() / TIMES);
}
