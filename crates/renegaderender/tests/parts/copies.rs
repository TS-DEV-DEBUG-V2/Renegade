// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/copies.rs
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

//! Copies of pictures that were drawn, by the 2D engine.

use super::stages::{machine, sides, white_triangle};
use super::*;

/// Copies the target, or something else as large, to `at`, which is `side` pixels wide. All of it goes to a place as large as `size`.
fn copy(m: &mut Machine, from: u64, at: u64, side: u32, size: u32, filter: u32) {
    let mut commands = Vec::new();
    let mut set = |method: u32, values: &[u32]| {
        commands.push(1 << 29 | (values.len() as u32) << 16 | 3 << 13 | method);
        commands.extend_from_slice(values);
    };
    set(0, &[0x902d]);
    set(0x200 / 4, &[0xd5, 0, 0, 1, 0, 0, side, side, 0, at as u32]);
    set(0x230 / 4, &[0xd5, 0, 0, 1, 0, 0, SIDE, SIDE, 0, from as u32]);
    set(0x88c / 4, &[filter]);
    set(0x8b0 / 4, &[0, 0, size, size]);
    // Whole pixels, and starting in the middle of the first.
    let step = SIDE / size;
    set(0x8c0 / 4, &[0, step, 0, step]);
    let half = [((step as u64) << 31) as u32, step / 2];
    set(0x8d0 / 4, &[half[0], half[1], half[0], half[1]]);
    let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
    m.write(COMMANDS, &bytes);
    let mut channel = Channel::default();
    channel.run(m, Entry { at: COMMANDS, words: commands.len() });
    channel.complete(m);
}

#[test]
fn drawn_pictures_are_copied() {
    let Some(mut m) = machine() else { return };
    let targets = (0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]);
    white_triangle(&mut m, &[targets, (0x487, vec![1]), (0x674, vec![0x3c])]);
    let drawn = sides(&mut m, TARGET, SIDE);
    assert!(drawn.contains(&true) && drawn.contains(&false));
    let at = TARGET + 0x8000;
    // As it is, and smaller, with both filters.
    copy(&mut m, TARGET, at, SIDE, SIDE, 1);
    assert_eq!(sides(&mut m, at, SIDE), drawn);
    for filter in [1, 0x11] {
        copy(&mut m, TARGET, at, SIDE / 2, SIDE / 2, filter);
        assert_eq!(sides(&mut m, at, SIDE / 2), drawn, "filter {filter:#x}");
    }
}

/// Programs copy depth as if it was colors. The copy is a depth buffer too.
#[test]
fn depth_is_copied() {
    let Some(mut m) = machine() else { return };
    let (depth, at) = (TARGET + 0x8000, TARGET + 0xc000);
    let targets = |depth: u64, side: u32| {
        [
            (0x200, vec![0, TARGET as u32, side, side, 0xd5, 0, 1]),
            (0x487, vec![1]),
            (0x3f8, vec![0, depth as u32, 0x14]),
            (0x48a, vec![side, side]),
            (0x54e, vec![1]),
        ]
    };
    // The triangle is in the middle, at 0.5.
    for (far, is_seen) in [(0.25f32, false), (0.75, true)] {
        let mut before = targets(depth, SIDE).to_vec();
        before.extend([(0x364, vec![far.to_bits()]), (0x674, vec![1])]);
        white_triangle(&mut m, &before);
        copy(&mut m, depth, at, SIDE / 2, SIDE / 2, 1);
        let mut before = targets(at, SIDE / 2).to_vec();
        const LESS: u32 = 2;
        before.extend([(0x674, vec![0x3c]), (0x4b3, vec![1]), (0x4c3, vec![LESS])]);
        white_triangle(&mut m, &before);
        assert_eq!(sides(&mut m, TARGET, SIDE / 2).contains(&true), is_seen, "behind {far}");
    }
}

/// Pictures of the screen go to memory in lines, where programs can look at them.
#[test]
fn drawn_pictures_go_to_memory() {
    let Some(mut m) = machine() else { return };
    let targets = (0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]);
    white_triangle(&mut m, &[targets, (0x487, vec![1]), (0x674, vec![0x3c])]);
    let drawn = sides(&mut m, TARGET, SIDE);
    let at = TARGET + 0x8000;
    let mut both = Vec::new();
    // The 2D engine, and the one that only knows bytes.
    for class in [0x902du32, 0xb0b5] {
        let mut commands = Vec::new();
        let mut set = |method: u32, values: &[u32]| {
            commands.push(1 << 29 | (values.len() as u32) << 16 | 3 << 13 | method);
            commands.extend_from_slice(values);
        };
        set(0, &[class]);
        if class == 0x902d {
            set(0x200 / 4, &[0xd5, 1, 0, 1, 0, SIDE * 4, SIDE, SIDE, 0, at as u32]);
            set(0x230 / 4, &[0xd5, 0, 0, 1, 0, 0, SIDE, SIDE, 0, TARGET as u32]);
            set(0x88c / 4, &[1]);
            set(0x8b0 / 4, &[0, 0, SIDE, SIDE]);
            set(0x8c0 / 4, &[0, 1, 0, 1, 0, 0, 0, 0]);
        } else {
            set(0x400 / 4, &[0, TARGET as u32, 0, at as u32, SIDE * 4, SIDE * 4, SIDE * 4, SIDE]);
            set(0x728 / 4, &[0, SIDE * 4, SIDE, 1, 0, 0]);
            // From tiles to lines, and more than one of them.
            set(0x300 / 4, &[2 | 1 << 8 | 1 << 9]);
        }
        let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
        m.write(at, &[0x55; (SIDE * SIDE * 4) as usize]);
        m.write(COMMANDS, &bytes);
        let mut channel = Channel::default();
        channel.run(&mut m, Entry { at: COMMANDS, words: commands.len() });
        channel.complete(&mut m);
        let pixels = m.memory[at as usize..][..(SIDE * SIDE * 4) as usize].to_vec();
        let (low, high, middle, above) = (4, SIDE - 5, SIDE / 2, SIDE / 2 - 6);
        let places = [(middle, low), (low, above), (high, above), (middle, high)];
        assert_eq!(places.map(|(x, y)| pixels[((y * SIDE + x) * 4) as usize] > 127), drawn, "class {class:#x}");
        both.push(pixels);
    }
    assert!(both[0] == both[1]);
}
