// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/shapes.rs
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

//! Textures of every shape, from memory and drawn.

use super::*;

/// The numbers of a texture description, with the largest level at `TEXELS`.
pub fn description(kind: u32, format: u32, numbers: u32, [width, height, deep]: [u32; 3]) -> Vec<u8> {
    let first = format | (numbers * 0b1_001_001_001) << 7 | (2 | 3 << 3 | 4 << 6 | 5 << 9) << 19;
    let words = [first, TEXELS as u32, 3 << 21, 0, width - 1 | kind << 23, height - 1 | (deep - 1) << 16 | 1 << 31, 0, 0];
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Every shape of texture has its parts in the right places, whether they come from memory or were drawn.
#[test]
fn shapes_of_textures() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    let mut m = Machine { memory: vec![0; 0x5_0000], renderer: Box::new(AheadRenderer::new(device, queue).unwrap()) };
    const FLOAT: (u32, u32) = (0x0f, 7);
    const UINT: (u32, u32) = (0x0f, 4);
    const PART: u64 = 512;
    let f = f32::to_bits;
    // The largest level, into r8 alone.
    let common = 1u64 << 31 | 0xff << 20 | 7 << 16 | 4 << 8 | 8;
    let sample = |shape: u64| 0xc038 << 48 | 1 << 55 | shape << 28 | common;
    let fetch = |shape: u64| 0xdc38 << 48 | shape << 28 | common;
    let value = |n: u32| f(1.0) + n;
    // Each part is one pixel in a block of its own.
    for n in 0..8 {
        m.write(TEXELS + n as u64 * PART, &value(n).to_le_bytes());
    }
    let mut run = |texture: Vec<u8>, before: &[(u32, Vec<u32>)], instruction: u64, at: [u32; 3]| {
        m.write(TEXTURES, &texture);
        // Nobody notices writes to memory here, so this looks at it again.
        run_after(&mut m, before, &[instruction], at)
    };
    let short = |v: u32| v & 0xff_ffff;
    let layers = |(format, numbers)| description(5, format, numbers, [1, 1, 8]);
    assert_eq!(run(layers(FLOAT), &[], sample(3), [5, f(0.5), f(0.5)]), short(value(5)), "a layer");
    assert_eq!(run(layers(UINT), &[], sample(3), [6, f(0.5), f(0.5)]), short(value(6)), "a layer of whole numbers");
    assert_eq!(run(layers(UINT), &[], fetch(3), [7, 0, 0]), short(value(7)), "a pixel of a layer");
    let volume = description(2, FLOAT.0, FLOAT.1, [1, 1, 8]);
    assert_eq!(run(volume.clone(), &[], sample(4), [f(0.5), f(0.5), f(3.5 / 8.0)]), short(value(3)), "a slice");
    assert_eq!(run(volume, &[], fetch(4), [0, 0, 6]), short(value(6)), "a pixel of a slice");
    let cube = description(3, FLOAT.0, FLOAT.1, [1, 1, 1]);
    for (face, axis) in (0..6).zip([[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]]) {
        assert_eq!(run(cube.clone(), &[], sample(6), axis.map(f)), short(value(face)), "face {face}");
    }

    // Layer 2 is drawn, and the others stay as they are in memory.
    let draw = [
        (0x200, vec![0, TEXELS as u32 + 2 * PART as u32, 1, 1, 0xe5, 0, 1]),
        (0x360, vec![value(100), 0, 0, 0]),
        (0x674, vec![0x3c]),
    ];
    assert_eq!(run(layers(FLOAT), &draw, sample(3), [2, f(0.5), f(0.5)]), short(value(100)), "a drawn layer");
    assert_eq!(run(layers(FLOAT), &[], sample(3), [1, f(0.5), f(0.5)]), short(value(1)), "the layer before it");

    // A slice of a volume. The layer size is that of the whole volume, and says nothing about slices.
    let draw = [
        (0x200, vec![0, TEXELS as u32, 1, 1, 0xe5, 1 << 16, 8, 8 * PART as u32 / 4, 5]),
        (0x360, vec![value(200), 0, 0, 0]),
        (0x674, vec![0x3c]),
        (0x205, vec![0, 1, 0, 0]),
    ];
    let volume = description(2, FLOAT.0, FLOAT.1, [1, 1, 8]);
    assert_eq!(run(volume.clone(), &draw, sample(4), [f(0.5), f(0.5), f(5.5 / 8.0)]), short(value(200)), "a drawn slice");
    assert_eq!(run(volume, &[], sample(4), [f(0.5), f(0.5), f(4.5 / 8.0)]), short(value(4)), "the slice before it");

    // A depth buffer, compared and as it is.
    const DEPTH: u32 = TARGET as u32 + 0x8000;
    let mut depth = description(1, 0x29, 2, [4, 4, 1]);
    depth[4..8].copy_from_slice(&DEPTH.to_le_bytes());
    let clear = [
        (0x3f8, vec![0, DEPTH, 0x14]),
        (0x48a, vec![4, 4]),
        (0x54e, vec![1]),
        (0x200, vec![0; 7]),
        (0x364, vec![f(0.75)]),
        (0x674, vec![1]),
        (0x54e, vec![0]),
    ];
    assert_eq!(run(depth.clone(), &clear, sample(2), [f(0.5), f(0.5), 0]), short(f(0.75)), "a depth");
    let compare = sample(2) & !(0xff << 20) | 1 << 50 | 6 << 20;
    const LESS_OR_EQUAL: u32 = 3 << 10;
    let sampler = [(0x8e0, vec![4, 0, SAMPLERS as u32, 0]), (0x8e4, vec![LESS_OR_EQUAL])];
    assert_eq!(run(depth.clone(), &sampler, compare, [f(0.5), f(0.5), f(0.4)]), short(f(1.0)), "nearer");
    assert_eq!(run(depth.clone(), &sampler, compare, [f(0.5), f(0.5), f(0.8)]), 0, "farther");

    // The stencil is another component of the same texture, with whole numbers.
    let mut stencil = description(1, 0x29, 2, [4, 4, 1]);
    let first = 0x29u32 | (2 | 4 << 3 | 2 << 6 | 2 << 9) << 7 | 0b011_011_011_011 << 19;
    stencil[..4].copy_from_slice(&first.to_le_bytes());
    stencil[4..8].copy_from_slice(&DEPTH.to_le_bytes());
    let clear = [
        (0x3f8, vec![0, DEPTH, 0x14]),
        (0x48a, vec![4, 4]),
        (0x54e, vec![1]),
        (0x200, vec![0; 7]),
        (0x368, vec![0xc1]),
        (0x674, vec![2]),
        (0x54e, vec![0]),
    ];
    assert_eq!(run(stencil, &clear, fetch(2), [1, 1, 0]), 0xc1, "a stencil");
    assert_eq!(run(depth.clone(), &[], sample(2), [f(0.5), f(0.5), 0]), short(f(0.75)), "the depth next to it");

    // Two layers of depth, as games have them for shadows near and far.
    const LAYER: u32 = 0x1000;
    let clear_layer = |layer: u32, value: f32| {
        [
            (0x3f8, vec![0, DEPTH + layer * LAYER, 0x14]),
            (0x54e, vec![1]),
            (0x200, vec![0; 7]),
            (0x364, vec![f(value)]),
            (0x674, vec![1]),
            (0x54e, vec![0]),
        ]
    };
    let mut both = vec![(0x48a, vec![32, 32])];
    both.extend(clear_layer(0, 0.75));
    both.extend(clear_layer(1, 0.375));
    // Of 32 by 32 pixels, so that each takes a whole block.
    let mut layers = description(5, 0x29, 2, [32, 32, 2]);
    layers[4..8].copy_from_slice(&DEPTH.to_le_bytes());
    assert_eq!(run(layers.clone(), &both, sample(3), [0, f(0.5), f(0.5)]), short(f(0.75)), "the first layer of depth");
    assert_eq!(run(layers, &both, sample(3), [1, f(0.5), f(0.5)]), short(f(0.375)), "the second layer of depth");
}
