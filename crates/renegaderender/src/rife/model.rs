// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/rife/model.rs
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

//! The weights of the network, as they come in the file of the project, and in the order that the shaders want.

/// Each block looks at the pictures with this part of their size, and has so many channels inside.
pub struct Block {
    pub scale: u32,
    channels: u32,
}

const fn block(scale: u32, channels: u32) -> Block {
    Block { scale, channels }
}

pub const BLOCKS: [Block; 4] = [block(8, 192), block(4, 128), block(2, 96), block(1, 64)];

/// Steps in the middle of a block, which add to what they get.
const MIDDLE: usize = 8;

/// The numbers have 16 bits. From https://github.com/nihui/rife-ncnn-vulkan, see the license beside the file.
static WEIGHTS: &[u8] = include_bytes!("../../models/rife-v4.6.bin");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layer {
    /// Channels that it gets and makes.
    pub from: u32,
    pub to: u32,
    pub stride: u32,
    /// Whether it adds what it got.
    pub adds: bool,
    /// Whether it makes a picture of twice the size.
    pub grows: bool,
}

fn layers(at: usize) -> Vec<Layer> {
    let channels = BLOCKS[at].channels;
    // Both pictures and the time. Later ones also get the mask and the ways.
    let input = if at == 0 { 7 } else { 12 };
    let layer = |from, to, stride| Layer { from, to, stride, adds: false, grows: false };
    let mut all = vec![layer(input, channels / 2, 2), layer(channels / 2, channels, 2)];
    all.extend([Layer { adds: true, ..layer(channels, channels, 1) }; MIDDLE]);
    all.push(Layer { grows: true, ..layer(channels, super::FOUND * 4, 1) });
    all
}

fn half(v: u16) -> f32 {
    let (sign, exponent, rest) = ((v as u32 >> 15) << 31, v as u32 >> 10 & 0x1f, v as u32 & 0x3ff);
    match exponent {
        // Too small for a one in front.
        0 => f32::from_bits(sign | (rest as f32 / (1u32 << 24) as f32).to_bits()),
        0x1f => f32::from_bits(sign | 0x7f80_0000 | rest << 13),
        _ => f32::from_bits(sign | (exponent + 112) << 23 | rest << 13),
    }
}

struct Reader(&'static [u8]);

impl Reader {
    fn bytes(&mut self, size: usize) -> &'static [u8] {
        let (now, rest) = self.0.split_at(size);
        self.0 = rest;
        now
    }

    fn weights(&mut self, count: usize) -> Vec<f32> {
        const HALVES: [u8; 4] = 0x0130_6b47u32.to_le_bytes();
        assert_eq!(self.bytes(4), HALVES, "the file of the network is another one");
        let all = self.bytes((count * 2).next_multiple_of(4));
        all.chunks_exact(2).take(count).map(|b| half(u16::from_le_bytes([b[0], b[1]]))).collect()
    }

    fn floats(&mut self, count: usize) -> Vec<f32> {
        self.bytes(count * 4).chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }
}

/// Four channels go together. For each four that come out, each place of the kernel and each four that go in there is a
/// matrix.
fn arrange(layer: Layer, weights: &[f32]) -> Vec<f32> {
    let side = if layer.grows { 4 } else { 3 };
    let places = side * side;
    let (from, to) = (layer.from as usize, layer.to as usize);
    let (from4, to4) = (from.div_ceil(4), to.div_ceil(4));
    let mut out = vec![0.0; to4 * places * from4 * 16];
    for (i, &v) in weights.iter().enumerate() {
        let (o, f, k) = (i / (from * places), i / places % from, i % places);
        out[((o / 4 * places + k) * from4 + f / 4) * 16 + f % 4 * 4 + o % 4] = v;
    }
    out
}

/// All blocks: what each step does, its weights, and what it adds to each channel.
pub fn read() -> Vec<Vec<(Layer, Vec<f32>, Vec<f32>)>> {
    let mut reader = Reader(WEIGHTS);
    let mut step = |layer: Layer| {
        let places = if layer.grows { 16 } else { 9 };
        let weights = reader.weights((layer.from * layer.to * places) as usize);
        (layer, arrange(layer, &weights), reader.floats(layer.to as usize))
    };
    let all = (0..BLOCKS.len()).map(|i| layers(i).into_iter().map(&mut step).collect()).collect();
    assert!(reader.0.is_empty(), "the file of the network is another one");
    all
}

#[test]
fn the_file_has_all_weights() {
    let all = read();
    assert_eq!(all.iter().map(Vec::len).collect::<Vec<_>>(), [11; 4]);
    assert!(all.iter().flatten().all(|(_, w, b)| w.iter().chain(b).all(|v| v.is_finite() && v.abs() < 100.0)));
    assert_eq!([0x3c00, 0xc000, 0x0001, 0x8000].map(half), [1.0, -2.0, 1.0 / (1 << 24) as f32, -0.0]);
}
