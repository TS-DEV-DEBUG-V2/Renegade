// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/packed.rs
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

//! Quick ways to unpack the attributes that models use most: small floats and fractions. Each loop knows at compile time
//! how large everything is.

use super::vertices::Source;

/// A float of 16 bits, without asking what kind of number it is until the end.
fn half(v: u16) -> u32 {
    // Moves the exponent. Numbers that were too small for one come out right too.
    const MOVE: f32 = f32::from_bits((254 - 15) << 23);
    let size = f32::from_bits((v as u32 & 0x7fff) << 13) * MOVE;
    // Infinity and what is not a number keep the highest exponent.
    let special = if size >= 65536.0 { 0xff << 23 } else { 0 };
    size.to_bits() | special | (v as u32 >> 15) << 31
}

fn each<const SIZE: usize, const N: usize>(
    source: &Source,
    out: &mut [u8],
    at: usize,
    stride_out: usize,
    read: impl Fn(&[u8; SIZE]) -> [u32; N],
) {
    let order = |i: usize| if source.reversed { [2, 1, 0, 3][i] } else { i };
    let mut from = source.offset;
    for vertex in out.chunks_exact_mut(stride_out) {
        let mut words = source.default;
        if let Some(bytes) = source.data.get(from..).and_then(|d| d.first_chunk()) {
            words[..N].copy_from_slice(&read(bytes));
            words = std::array::from_fn(|i| words[order(i)]);
        }
        super::put_words(&mut vertex[at..at + 16], words);
        from += source.stride;
    }
}

/// `false` if there is nothing quicker than the general way.
pub(super) fn unpack(source: &Source, out: &mut [u8], at: usize, stride_out: usize) -> bool {
    let short = |b: &[u8], i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let signed = |v: i32, most: f32| (v as f32 / most).max(-1.0).to_bits();
    let share = |v: u32, most: f32| (v as f32 / most).to_bits();
    match (source.layout.bits, source.layout.kind) {
        ([16, 16, 16, 16], 7) => each(source, out, at, stride_out, |b: &[u8; 8]| [0, 1, 2, 3].map(|i| half(short(b, i)))),
        ([16, 16], 7) => each(source, out, at, stride_out, |b: &[u8; 4]| [0, 1].map(|i| half(short(b, i)))),
        ([16, 16, 16, 16], 1) => {
            each(source, out, at, stride_out, |b: &[u8; 8]| [0, 1, 2, 3].map(|i| signed(short(b, i) as i16 as i32, 32767.0)))
        }
        ([16, 16], 1) => each(source, out, at, stride_out, |b: &[u8; 4]| [0, 1].map(|i| signed(short(b, i) as i16 as i32, 32767.0))),
        ([16, 16], 2) => each(source, out, at, stride_out, |b: &[u8; 4]| [0, 1].map(|i| share(short(b, i) as u32, 65535.0))),
        ([8, 8, 8, 8], 1) => each(source, out, at, stride_out, |b: &[u8; 4]| b.map(|v| signed(v as i8 as i32, 127.0))),
        ([8, 8, 8, 8], 2) => each(source, out, at, stride_out, |b: &[u8; 4]| b.map(|v| share(v as u32, 255.0))),
        ([8, 8, 8, 8], 3) => each(source, out, at, stride_out, |b: &[u8; 4]| b.map(|v| v as i8 as u32)),
        ([8, 8, 8, 8], 4) => each(source, out, at, stride_out, |b: &[u8; 4]| b.map(|v| v as u32)),
        ([10, 10, 10, 2], 1) => each(source, out, at, stride_out, |b: &[u8; 4]| {
            let v = u32::from_le_bytes(*b) as i32;
            [signed(v << 22 >> 22, 511.0), signed(v << 12 >> 22, 511.0), signed(v << 2 >> 22, 511.0), signed(v >> 30, 1.0)]
        }),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn halves_are_those_of_the_general_way() {
        for v in 0..=u16::MAX {
            assert_eq!(super::half(v), super::super::half(v as u32).to_bits(), "{v:#x}");
        }
    }
}
