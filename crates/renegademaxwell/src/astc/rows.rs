// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/astc/rows.rs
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

//! Decodes large ASTC textures on several threads, as whole levels of a game's textures come at once while it loads.

use super::{decode_into, BLOCK};

/// Starting a thread takes about as long as decoding a few hundred blocks, so each has to be worth it.
const LEAST_BLOCKS: usize = 2048;
/// The game itself needs the others.
const MOST_THREADS: usize = 6;

/// Decodes blocks that follow each other in rows, to 4 bytes for each pixel.
pub fn decode(data: &[u8], width: usize, height: usize, block: (usize, usize), srgb: bool) -> Vec<u8> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let blocks = width.div_ceil(block.0) * height.div_ceil(block.1);
    decode_on((blocks / LEAST_BLOCKS).clamp(1, cores.min(MOST_THREADS)), data, width, height, block, srgb)
}

fn decode_on(threads: usize, data: &[u8], width: usize, height: usize, block: (usize, usize), srgb: bool) -> Vec<u8> {
    let mut out = vec![0; width * height * 4];
    if threads <= 1 || out.is_empty() {
        decode_into(data, width, height, block, srgb, &mut out);
        return out;
    }
    let rows = height.div_ceil(block.1).div_ceil(threads);
    let (bytes, pixels) = (rows * width.div_ceil(block.0) * BLOCK, rows * block.1 * width * 4);
    std::thread::scope(|scope| {
        let mut parts = data.chunks(bytes).zip(out.chunks_mut(pixels));
        // One part is for this thread.
        let own = parts.next();
        for (data, out) in parts {
            scope.spawn(move || decode_into(data, width, out.len() / (width * 4), block, srgb, out));
        }
        if let Some((data, out)) = own {
            decode_into(data, width, out.len() / (width * 4), block, srgb, out);
        }
    });
    out
}

#[test]
fn threads_change_nothing() {
    // Anything is a block, or a mistake in one, which has to look the same as well.
    let mut seed = 1u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as u8
    };
    for (width, height, block) in [(130, 97, (6, 5)), (64, 64, (4, 4)), (7, 90, (8, 8)), (50, 3, (12, 12))] {
        let data: Vec<u8> = (0..usize::div_ceil(width, block.0) * usize::div_ceil(height, block.1) * BLOCK).map(|_| random()).collect();
        let one = decode_on(1, &data, width, height, block, false);
        for threads in 2..8 {
            assert!(decode_on(threads, &data, width, height, block, false) == one, "{width}x{height} on {threads}");
        }
        // Too little data leaves the rest black, and is no reason to stop.
        assert_eq!(decode_on(3, &data[..data.len() / 2], width, height, block, false).len(), one.len());
    }
}
