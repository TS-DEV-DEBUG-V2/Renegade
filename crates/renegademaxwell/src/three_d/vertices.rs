// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/vertices.rs
//   Part of: renegademaxwell - the guest's GPU: command engines, textures and shader translation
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

//! Unpacking the attributes of many vertices at once.

use super::{put_words, VertexFormat};

/// Where an attribute is in what was read, and how it is packed.
pub(super) struct Source<'a> {
    pub data: &'a [u8],
    pub offset: usize,
    pub stride: usize,
    pub layout: VertexFormat,
    pub reversed: bool,
    /// For components that are not there.
    pub default: [u32; 4],
}

impl Source<'_> {
    /// Writes 4 words to `at` in every `stride_out` bytes of `out`.
    pub fn unpack(&self, out: &mut [u8], at: usize, stride_out: usize) {
        // What is past the end is zero.
        let bytes = |i: usize, size: usize| self.data.get(i * self.stride + self.offset..)?.get(..size);
        let is_plain = self.layout.bits[0] == 32 && matches!(self.layout.kind, 3 | 4 | 7);
        if is_plain && !self.reversed {
            // These only have to be copied.
            let size = self.layout.size();
            let vertices = out.chunks_exact_mut(stride_out).map(|v| &mut v[at..at + 16]);
            let mut default = [0; 16];
            put_words(&mut default, self.default);
            for (i, v) in vertices.enumerate() {
                v.copy_from_slice(&default);
                if let Some(bytes) = bytes(i, size) {
                    v[..size].copy_from_slice(bytes);
                }
            }
        } else if !super::packed::unpack(self, out, at, stride_out) {
            let vertices = out.chunks_exact_mut(stride_out).map(|v| &mut v[at..at + 16]);
            for (i, v) in vertices.enumerate() {
                let words = bytes(i, self.layout.size());
                put_words(v, words.map_or(self.default, |b| self.layout.unpack(b, self.reversed, self.default)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_ways_agree_with_the_general_one() {
        let data: Vec<u8> = (0..200u32).map(|i| (i * 37 + 11) as u8).collect();
        for (size, kind) in [
            (1, 7), (2, 7), (4, 3), (0x12, 4), (0x0a, 1), (0x0a, 2), (0x0a, 3), (0x0a, 4), (0x0a, 5), (0x03, 1), (0x03, 7),
            (0x05, 7), (0x0f, 1), (0x0f, 2), (0x0f, 7), (0x30, 1), (0x30, 2),
        ] {
            for reversed in [false, true] {
                let default = [0, 0, 0, 1f32.to_bits()];
                let layout = || VertexFormat::new(size, kind).unwrap();
                let source = Source { data: &data, offset: 4, stride: 20, layout: layout(), reversed, default };
                let mut out = vec![0; 12 * 40];
                source.unpack(&mut out, 16, 40);
                for i in 0..12 {
                    let words = match data.get(i * 20 + 4..i * 20 + 4 + layout().size()) {
                        Some(bytes) => layout().unpack(bytes, reversed, default),
                        None => default,
                    };
                    let mut right = [0; 16];
                    put_words(&mut right, words);
                    assert_eq!(out[i * 40 + 16..i * 40 + 32], right, "vertex {i} of {size:#x}, {kind}");
                }
            }
        }
    }
}
