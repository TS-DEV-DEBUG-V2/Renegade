// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/sieve.rs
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

//! Tells quickly where nothing is. Draws ask about many places, and shaders wrote to only a few.

const BITS: u64 = 1 << 15;
/// How many parts of memory a range may have something in.
const MOST: u64 = 64;
/// A sieve for parts of 4096 bytes, and one for parts of 256.
pub(super) type Coarse = Sieve<12>;
pub(super) type Fine = Sieve<8>;

#[derive(Clone)]
pub(super) struct Sieve<const PART: u32> {
    words: Box<[u64; BITS as usize / 64]>,
    /// The words that are not zero, or too many to be worth noting. Most sieves are cleared with little in them.
    used: Vec<u16>,
}

/// So many words are quicker to clear one by one than all of them at once.
const FEW: usize = 64;

impl<const PART: u32> Default for Sieve<PART> {
    fn default() -> Self {
        Sieve { words: Box::new([0; BITS as usize / 64]), used: Vec::new() }
    }
}

/// The bits of all parts in a range, or `None` if there are too many to look at each.
#[inline]
fn bits<const PART: u32>(from: u64, to: u64) -> Option<impl Iterator<Item = u64>> {
    let parts = from >> PART..to.div_ceil(1 << PART);
    (parts.end.saturating_sub(parts.start) <= MOST).then(|| parts.map(|p| (p ^ p >> 15) % BITS))
}

impl<const PART: u32> Sieve<PART> {
    /// Buffers up to this size always fit.
    pub const LONGEST: u64 = (MOST - 1) << PART;

    /// Whether such a range can be looked up.
    pub fn can_tell(from: u64, to: u64) -> bool {
        to - from <= Self::LONGEST
    }

    pub fn add(&mut self, from: u64, to: u64) {
        match bits::<PART>(from, to) {
            Some(bits) => bits.for_each(|b| {
                let word = &mut self.words[b as usize / 64];
                if *word == 0 && self.used.len() <= FEW {
                    self.used.push((b / 64) as u16);
                }
                *word |= 1 << (b % 64);
            }),
            None => {
                self.words.fill(u64::MAX);
                self.used.resize(FEW + 1, 0);
            }
        }
    }

    pub fn may_touch(&self, from: u64, to: u64) -> bool {
        bits::<PART>(from, to).is_none_or(|mut bits| bits.any(|b| self.words[b as usize / 64] >> (b % 64) & 1 != 0))
    }

    pub fn clear(&mut self) {
        if self.used.len() > FEW {
            self.words.fill(0);
        } else {
            self.used.iter().for_each(|&w| self.words[w as usize] = 0);
        }
        self.used.clear();
    }
}

#[test]
fn never_misses_what_is_there() {
    let mut sieve = Coarse::default();
    assert!(!sieve.may_touch(0, 0x4_0000));
    sieve.add(0x1_2fff, 0x1_3001);
    assert!(sieve.may_touch(0x1_2000, 0x1_2001) && sieve.may_touch(0x1_3fff, 0x1_4000) && sieve.may_touch(0, 0x1000_0000));
    assert!(!sieve.may_touch(0x1_4000, 0x1_5000) && !sieve.may_touch(0x1_1000, 0x1_2000));
    sieve.clear();
    assert!(!sieve.may_touch(0x1_2fff, 0x1_3000));
    let mut fine = Fine::default();
    fine.add(0x1_2ff0, 0x1_3010);
    assert!(fine.may_touch(0x1_2000, 0x1_3000) && !fine.may_touch(0x1_2000, 0x1_2f00) && !fine.may_touch(0x1_3100, 0x1_4000));
    sieve.add(0, 0x100_0000);
    assert!(sieve.may_touch(0x5000_0000, 0x5000_0001));
    sieve.clear();
    assert!(sieve.words.iter().all(|&w| w == 0));
    // More words than are noted, and then only one.
    for count in [1000, 1] {
        (0..count).for_each(|i| sieve.add(i << 18, (i << 18) + 1));
        assert!(sieve.may_touch((count - 1) << 18, count << 18));
        sieve.clear();
        assert!(sieve.words.iter().all(|&w| w == 0));
    }
}
