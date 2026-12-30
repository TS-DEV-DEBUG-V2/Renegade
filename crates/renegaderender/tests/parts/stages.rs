// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/stages.rs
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

use super::*;

pub const EXIT: u64 = 0xe300_0000_0007_000f;
pub const GEOMETRY: u32 = 0x1000;
/// Layers of the targets follow each other this closely.
const LAYER: u32 = 0x4000;

pub fn machine() -> Option<Machine> {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return None;
    };
    Some(Machine { memory: vec![0; 0x5_0000], renderer: Box::new(AheadRenderer::new(device, queue).unwrap()) })
}

pub fn number(r: u64, v: u32) -> u64 {
    0x0100_0000_0007_f000 | (v as u64) << 20 | r
}

/// Draws a white triangle over the lower left half, after other commands.
pub fn white_triangle(m: &mut Machine, before: &[(u32, Vec<u32>)]) {
    let f = f32::to_bits;
    m.write(CODE, &shader(&[], &[attribute(false, 0, 0x80), attribute(true, 0, 0x70), EXIT]));
    let mut code: Vec<u64> = (0..8).map(|r| number(r, f(1.0))).collect();
    code.push(EXIT);
    m.write(CODE + 0x800, &shader(&[(18, 0xff)], &code));
    m.write(VERTICES, &[0x81, 0x81, 0x7f, 0x81, 0x81, 0x7f]);
    let mut commands = Vec::new();
    let mut set = |method: u32, values: &[u32]| {
        commands.push(1 << 29 | (values.len() as u32) << 16 | method);
        commands.extend_from_slice(values);
    };
    let half = SIDE as f32 / 2.0;
    set(0x280, &[f(half), f(-half), f(0.5), f(half), f(half), f(0.5)]);
    set(0x680, &[0x1111, 0x1111]);
    set(0x582, &[0, CODE as u32]);
    set(0x810, &[0x11, 0]);
    set(0x850, &[0x51, 0x800]);
    set(0x458, &[0x18 << 21 | 1 << 27]);
    set(0x700, &[1 << 12 | 2, 0, VERTICES as u32]);
    set(0x7c0, &[0, VERTICES as u32 + 5]);
    before.iter().for_each(|(method, values)| set(*method, values));
    let kind = before.iter().find(|b| b.0 == 0x586).map_or(4, |b| b.1[0]);
    set(0x586, &[kind]);
    set(0x35d, &[0, 3]);
    let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
    m.write(COMMANDS, &bytes);
    let mut channel = Channel::default();
    channel.run(m, Entry { at: COMMANDS, words: commands.len() });
    channel.complete(m);
}

/// Whether pixels near the middle of each side are white: at the top, left, right and bottom.
pub fn sides(m: &mut Machine, at: u64, side: u32) -> [bool; 4] {
    let mut pixels = Vec::new();
    assert_eq!(m.renderer.picture(at, &mut pixels), Some((side, side)));
    let (low, high, middle, above) = (4, side - 5, side / 2, side / 2 - 6);
    [(middle, low), (low, above), (high, above), (middle, high)].map(|(x, y)| pixels[((y * side + x) * 4) as usize] > 127)
}

/// A geometry program gives each layer a triangle of its own, the first one mirrored.
#[test]
fn geometry_and_layers() {
    let Some(mut m) = machine() else { return };
    let emit = |cut: u64| 0xfbe0_0000_0007_0000 | 1 << 39 | cut << 40 | 0xff << 20 | 0xff << 8 | 0xff;
    let mut code = Vec::new();
    for layer in 0..2 {
        for vertex in 0..3 {
            code.push(number(8, vertex));
            // The position of that vertex.
            code.push(attribute(false, 0, 0x70) & !(0xff << 39) | 8 << 39);
            if layer == 0 {
                code.push(0x5c58_0000_0007_ff00 | 1 << 45);
            }
            code.push(number(9, layer));
            code.push(0xeff0_7f80_0007_ff00 | 0x64 << 20 | 9);
            code.push(attribute(true, 0, 0x70));
            code.push(emit((vertex == 2) as u64));
        }
    }
    code.push(EXIT);
    m.write(CODE + GEOMETRY as u64, &shader(&[(3, 7 << 24), (4, 6)], &code));
    let targets = (0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 2, LAYER / 4]);
    let clear = |layer: u32| (0x674, vec![0x3c | layer << 10]);
    white_triangle(&mut m, &[targets, (0x487, vec![1]), clear(0), clear(1), (0x840, vec![0x41, GEOMETRY])]);
    assert_eq!(sides(&mut m, TARGET, SIDE), [false, false, true, true], "the mirrored one");
    assert_eq!(sides(&mut m, TARGET + LAYER as u64, SIDE), [false, true, false, true], "the other one");
}

/// More comes out of each primitive than goes in, as one strip.
#[test]
fn geometry_makes_strips() {
    let Some(mut m) = machine() else { return };
    let f = f32::to_bits;
    let mut code = vec![number(2, 0), number(3, f(1.0))];
    // A rectangle over everything, whatever goes in. Only one side of triangles shows.
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        code.extend([number(0, f(x)), number(1, f(y)), attribute(true, 0, 0x70)]);
        code.push(0xfbe0_0000_0007_0000 | 1 << 39 | 0xff << 20 | 0xff << 8 | 0xff);
    }
    code.push(EXIT);
    m.write(CODE + GEOMETRY as u64, &shader(&[(3, 7 << 24), (4, 4)], &code));
    let targets = (0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]);
    let geometry = (0x840, vec![0x41, GEOMETRY]);
    let mut seen = Vec::new();
    for front in [0x900, 0x901] {
        let cull = (0x646, vec![1, front, 0x405]);
        white_triangle(&mut m, &[targets.clone(), (0x487, vec![1]), (0x674, vec![0x3c]), geometry.clone(), cull]);
        seen.push(sides(&mut m, TARGET, SIDE));
    }
    seen.sort();
    assert_eq!(seen, [[false; 4], [true; 4]], "both triangles look the same way");
}

#[test]
fn targets_of_different_sizes() {
    let Some(mut m) = machine() else { return };
    let small = TARGET as u32 + 0x8000;
    let before = [
        (0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]),
        (0x210, vec![0, small, SIDE / 2, SIDE / 2, 0xd5, 0, 1]),
        (0x487, vec![2 | 1 << 7]),
        (0x674, vec![0x3c]),
        (0x674, vec![0x3c | 1 << 6]),
    ];
    white_triangle(&mut m, &before);
    assert_eq!(sides(&mut m, TARGET, SIDE), [false, true, false, true]);
    // It has the upper left quarter of the same picture.
    assert_eq!(sides(&mut m, small as u64, SIDE / 2), [false, true, false, true]);
}

/// Draws change textures, and later ones see that.
#[test]
fn draws_write_to_images() {
    let Some(mut m) = machine() else { return };
    let f = f32::to_bits;
    let sample = 0xc038u64 << 48 | 1 << 55 | 2 << 28 | 1 << 31 | 0xff << 20 | 7 << 16 | 4 << 8 | 8;
    let image = |top: u64| top << 48 | 1 << 51 | 3 << 33 | 7 << 16 | 4 << 8 | 8;

    // Red and green of pixel 2, 1.
    m.write(TEXTURES, &shapes::description(1, 0x08, 2, [4, 4, 1]));
    let colors = [number(8, f(1.0)), number(9, f(1.0)), number(10, 0), number(11, f(0.0))];
    let store = [&colors[..], &[image(0xeb20) | 0xf << 20]].concat();
    run_fragment(&mut m, &store, [2, 1, 0]);
    assert_eq!(run_fragment(&mut m, &[sample], [f(0.6), f(0.3), 0]), f(1.0) & 0xff_ffff, "a written pixel");
    assert_eq!(run_fragment(&mut m, &[sample], [f(0.1), f(0.3), 0]), 0, "another one");
    assert_eq!(run_fragment(&mut m, &[image(0xeb10) | 4 << 20], [2, 1, 0]), 0xffff, "the pixel as it is in memory");

    // Every pixel that is drawn adds 1, and only those.
    m.write(TEXTURES, &shapes::description(1, 0x0f, 4, [4, 4, 1]));
    m.renderer.written(TEXELS, 0x1000);
    run_fragment(&mut m, &[image(0xea60) | 6 << 20], [1, 1, 1]);
    let count = run_fragment(&mut m, &[image(0xeb10) | 4 << 20], [1, 1, 0]);
    assert!((6..=10).contains(&count), "{count} pixels");
    // The largest number stays.
    run_fragment(&mut m, &[image(0xea60) | 2 << 29 | 6 << 20], [1, 1, 77]);
    run_fragment(&mut m, &[image(0xea60) | 2 << 29 | 6 << 20], [1, 1, 5]);
    assert_eq!(run_fragment(&mut m, &[image(0xeb10) | 4 << 20], [1, 1, 0]), 77);
    // Pixels are swapped only if they are what someone expects.
    let swap = |from: u32| [number(6, from), number(7, 9), image(0xeac0) | 6 << 20];
    run_fragment(&mut m, &swap(5), [1, 1, 0]);
    assert_eq!(run_fragment(&mut m, &[image(0xeb10) | 4 << 20], [1, 1, 0]), 77);
    run_fragment(&mut m, &swap(77), [1, 1, 0]);
    assert_eq!(run_fragment(&mut m, &[image(0xeb10) | 4 << 20], [1, 1, 0]), 9);
}

/// Each of the 4 pixels has an offset of its own.
#[test]
fn gathers_with_four_offsets() {
    let Some(mut m) = machine() else { return };
    let f = f32::to_bits;
    let value = |x: u32, y: u32| f(1.0) + y * 4 + x;
    for y in 0..4 {
        let row: Vec<u8> = (0..4).flat_map(|x| value(x, y).to_le_bytes()).collect();
        // Blocks have pairs of rows next to each other.
        m.write(TEXELS + (y / 2 * 64 + y % 2 * 16) as u64, &row);
    }
    m.write(TEXTURES, &shapes::description(1, 0x0f, 7, [4, 4, 1]));
    let pair = |[a, b]: [i32; 2], [c, d]: [i32; 2]| (a & 0xff | (b & 0xff) << 8 | (c & 0xff) << 16 | (d & 0xff) << 24) as u32;
    let offsets = [[0, 0], [1, 0], [-1, 1], [2, 2]];
    for (i, [x, y]) in offsets.into_iter().enumerate() {
        let gather = 0xc838u64 << 48 | 2 << 54 | 2 << 28 | 1 << (31 + i) | 6 << 20 | 7 << 16 | 4 << 8 | 8;
        let code = [number(6, pair(offsets[0], offsets[1])), number(7, pair(offsets[2], offsets[3])), gather];
        let seen = run_fragment(&mut m, &code, [f(0.5), f(0.5), 0]);
        assert_eq!(seen, value((1 + x) as u32, (1 + y) as u32) & 0xff_ffff, "offset {i}");
    }
}
