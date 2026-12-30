// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/ranges.rs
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

//! Buffers by where they are in guest memory, so that those in some part of it are found without looking at all of them.

use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub(super) struct Ranges {
    /// Size and GPU address by place.
    all: BTreeMap<u64, (u32, u64)>,
    /// No buffer is longer than this.
    longest: u64,
}

impl Ranges {
    pub fn insert(&mut self, place: u64, (size, at): (u32, u64)) {
        self.longest = self.longest.max(size as u64);
        self.all.insert(place, (size, at));
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Whether a buffer of exactly this size starts there.
    pub fn has(&self, place: u64, size: u32) -> bool {
        self.all.get(&place).is_some_and(|b| b.0 == size)
    }

    /// Those that have something between two places.
    pub fn touching(&self, from: u64, to: u64) -> impl Iterator<Item = (u64, (u32, u64))> + '_ {
        let start = from.saturating_sub(self.longest).min(to);
        self.all.range(start..to).map(|(&place, &b)| (place, b)).filter(move |(place, b)| from < place + b.0 as u64)
    }

    /// The one that all of a range is in, with its size.
    pub fn holding(&self, place: u64, size: u64) -> Option<(u64, u32)> {
        let mut candidates = self.touching(place, place + size.max(1));
        candidates.find(|&(at, b)| at <= place && place + size <= at + b.0 as u64).map(|(at, b)| (at, b.0))
    }

    pub fn remove(&mut self, place: u64) {
        self.all.remove(&place);
        if self.all.is_empty() {
            self.longest = 0;
        }
    }

    pub fn take(&mut self) -> Vec<(u64, (u32, u64))> {
        std::mem::take(self).all.into_iter().collect()
    }
}

#[test]
fn finds_what_is_in_a_part_of_memory() {
    let mut ranges = Ranges::default();
    ranges.insert(100, (50, 1));
    ranges.insert(120, (4, 2));
    ranges.insert(200, (10, 3));
    let touching = |r: &Ranges, from, to| r.touching(from, to).map(|(at, _)| at).collect::<Vec<_>>();
    assert_eq!(touching(&ranges, 0, 100), []);
    assert_eq!(touching(&ranges, 0, 101), [100]);
    assert_eq!(touching(&ranges, 122, 201), [100, 120, 200]);
    assert_eq!(touching(&ranges, 149, 150), [100]);
    assert_eq!(touching(&ranges, 150, 200), []);
    assert_eq!(ranges.holding(130, 20), Some((100, 50)));
    assert_eq!(ranges.holding(130, 21), None);
    assert!(ranges.has(120, 4) && !ranges.has(120, 5) && !ranges.has(121, 4));
    ranges.remove(100);
    assert_eq!(touching(&ranges, 122, 201), [120, 200]);
    assert_eq!(ranges.take().len(), 2);
    assert!(ranges.is_empty());
}
