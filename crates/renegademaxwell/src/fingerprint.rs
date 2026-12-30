// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/fingerprint.rs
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

//! A quick hash for large pieces of memory, to see whether they are still the same. It is not made to stand up to
//! anybody who wants two pieces to look alike.

/// Large odd numbers without a pattern.
const KEYS: [u64; 4] = [0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f, 0x1656_67b1_9e37_79f9, 0xd6e8_feb8_6659_fd93];

/// Multiplies to 128 bits and folds both halves, so that every bit counts everywhere.
fn mix(x: u64, y: u64) -> u64 {
    let product = x as u128 * y as u128;
    product as u64 ^ (product >> 64) as u64
}

pub fn of(data: &[u8]) -> u64 {
    let word = |bytes: &[u8]| u64::from_le_bytes(bytes.try_into().unwrap());
    let mut lanes = KEYS;
    let mut blocks = data.chunks_exact(64);
    for block in &mut blocks {
        for (i, lane) in lanes.iter_mut().enumerate() {
            let (x, y) = (word(&block[i * 16..i * 16 + 8]), word(&block[i * 16 + 8..i * 16 + 16]));
            *lane = mix(*lane ^ x, y ^ KEYS[i]).wrapping_add(x);
        }
    }
    let mut all = lanes.iter().zip(KEYS).fold(data.len() as u64, |all, (&lane, key)| mix(all ^ lane, key));
    for piece in blocks.remainder().chunks(8) {
        let mut last = [0; 8];
        last[..piece.len()].copy_from_slice(piece);
        all = mix(all ^ u64::from_le_bytes(last), KEYS[1]).wrapping_add(KEYS[2]);
    }
    mix(all, KEYS[3])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_change_shows() {
        let data: Vec<u8> = (0..300).map(|i| (i * 7) as u8).collect();
        let mut seen = std::collections::HashSet::new();
        for length in 0..=data.len() {
            assert!(seen.insert(of(&data[..length])));
        }
        for bit in 0..data.len() * 8 {
            let mut other = data.clone();
            other[bit / 8] ^= 1 << (bit % 8);
            assert!(seen.insert(of(&other)), "bit {bit}");
        }
        // Zeros and moved parts are not the same either.
        assert!(seen.insert(of(&[0; 64])) && seen.insert(of(&[0; 128])));
        let turned: Vec<u8> = data[64..128].iter().chain(&data[..64]).copied().collect();
        assert!(seen.insert(of(&turned)));
    }
}
