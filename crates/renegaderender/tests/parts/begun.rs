// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/begun.rs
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

//! Surfaces that start with pictures which the program loaded.

use super::stages::{machine, sides, white_triangle};
use super::*;

const BYTES: usize = (SIDE * SIDE * 4) as usize;
/// The pixels that the triangle does not touch.
const NOT_DRAWN: [usize; 2] = [0, 2];

/// Notices writes by looking at what is there.
struct Watching<'a>(&'a mut Machine);

impl Watching<'_> {
    fn print(&self, at: u64, size: usize) -> u64 {
        self.0.memory[at as usize..][..size].iter().fold(7, |all, &b| all * 31 % 0xffff_fffb + b as u64)
    }
}

impl Host for Watching<'_> {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.0.read(at, out)
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        self.0.write(at, data);
        true
    }

    fn increment_syncpoint(&mut self, _: u32) {}

    fn time(&self) -> u64 {
        0
    }

    fn watch(&mut self, at: u64, size: usize) -> Option<(u64, u64)> {
        Some((at, self.print(at, size)))
    }

    fn unchanged(&self, at: u64, size: usize, watch: Option<(u64, u64)>) -> bool {
        watch == Some((at, self.print(at, size)))
    }

    fn renderer(&mut self) -> Option<&mut dyn Renderer> {
        Some(self.0.renderer.as_mut())
    }
}

fn target() -> [(u32, Vec<u32>); 2] {
    [(0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]), (0x487, vec![1])]
}

fn looks(m: &mut Machine) -> [bool; 4] {
    sides(m, TARGET, SIDE)
}

#[test]
fn loaded_pictures_are_drawn_on() {
    let Some(mut m) = machine() else { return };
    white_triangle(&mut m, &target());
    let drawn = looks(&mut m);
    assert!(NOT_DRAWN.iter().all(|&i| !drawn[i]) && drawn.contains(&true), "{drawn:?}");

    let Some(mut m) = machine() else { return };
    m.write(TARGET, &[255; BYTES]);
    white_triangle(&mut m, &target());
    assert_eq!(looks(&mut m), [true; 4], "what was loaded is still there");

    // Lines and tiles are not in the same order.
    let Some(mut m) = machine() else { return };
    m.write(TARGET, &[255; 64]);
    white_triangle(&mut m, &target());
    let mut pixels = Vec::new();
    m.renderer.picture(TARGET, &mut pixels);
    // 64 bytes of a tile are 8 pixels in two lines. The triangle is where y is larger than x.
    let side = SIDE as usize;
    let above = (0..side * side).filter(|i| i % side > i / side && pixels[i * 4] == 255);
    assert_eq!(above.map(|i| (i % side, i / side)).collect::<Vec<_>>(), (1..8).map(|x| (x, 0)).chain((2..8).map(|x| (x, 1))).collect::<Vec<_>>());

    // Whatever was there, a clear is the start.
    let Some(mut m) = machine() else { return };
    m.write(TARGET, &[255; BYTES]);
    let mut before = target().to_vec();
    before.push((0x674, vec![0x3c]));
    white_triangle(&mut m, &before);
    assert_eq!(looks(&mut m), drawn);
}

/// As for the next level of a game, in the same memory.
#[test]
fn another_picture_replaces_what_was_drawn() {
    let Some(mut m) = machine() else { return };
    white_triangle(&mut m, &target());
    let drawn = looks(&mut m);
    let words = m.memory[COMMANDS as usize..].chunks(4).rposition(|w| w != [0; 4]).unwrap() + 1;
    let Some(mut m2) = machine() else { return };
    m2.memory = m.memory;
    let mut channel = Channel::default();
    let mut run = |m: &mut Machine| {
        let mut host = Watching(m);
        channel.run(&mut host, Entry { at: COMMANDS, words });
        channel.complete(&mut host);
        looks(m)
    };
    assert_eq!(run(&mut m2), drawn);
    assert_eq!(run(&mut m2), drawn);
    m2.write(TARGET, &[255; BYTES]);
    assert_eq!(run(&mut m2), [true; 4]);
    assert_eq!(run(&mut m2), [true; 4]);
    m2.write(TARGET, &[0; BYTES]);
    assert_eq!(run(&mut m2), drawn);
}
