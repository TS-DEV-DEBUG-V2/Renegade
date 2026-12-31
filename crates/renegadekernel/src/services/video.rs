// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/video.rs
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

//! What programs give the parts of the chip that decode films and convert pictures. The work itself is in `films`.

/// Lists of commands: the memory object that each is in, where it starts there, and its words.
pub fn lists(a: &[u8]) -> Option<Vec<(u32, u32, u32)>> {
    const HEADER: usize = 16;
    const MOST: u32 = 0x400;
    const MOST_WORDS: u32 = 0x1_0000;
    let word = |at: usize| a.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let count = word(0).filter(|&c| c <= MOST)? as usize;
    let list = |i: usize| Some((word(HEADER + i * 12)?, word(HEADER + i * 12 + 4)?, word(HEADER + i * 12 + 8)?.min(MOST_WORDS)));
    (0..count).map(list).collect()
}

/// Syncpoints that a submission will increment, how often, and where the values after it belong.
pub fn increments(a: &[u8]) -> Option<Vec<(u32, u32, usize)>> {
    const HEADER: usize = 16;
    const MOST: usize = 0x1000;
    let word = |at: usize| a.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let count = |i: usize| word(i * 4).map(|c| c as usize).filter(|&c| c <= MOST);
    let (commands, moves, points, fences) = (count(0)?, count(1)?, count(2)?, count(3)?);
    // Command lists, addresses to put into them, and how far those are shifted.
    let start = HEADER + commands * 12 + moves * 16 + moves * 4;
    let end = start + points * 20;
    (0..points)
        .map(|i| Some((word(start + i * 20)?, word(start + i * 20 + 4)?, if i < fences { end + i * 4 } else { usize::MAX })))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submissions() {
        let mut words = vec![1u32, 1, 1, 1];
        words.extend([5, 6, 7]);
        words.extend([0; 4 + 1]);
        words.extend([9, 2, 0, 0, 0, 0]);
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(increments(&bytes), Some(vec![(9, 2, 16 + 32 + 20)]));
        assert_eq!(increments(&bytes[..40]), None);
        assert_eq!((lists(&bytes), lists(&bytes[..20])), (Some(vec![(5, 6, 7)]), None));
    }
}
