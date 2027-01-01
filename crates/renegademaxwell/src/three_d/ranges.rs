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

use super::sieve::{Coarse, Fine};

/// Buffers up to each of these sizes are kept apart, and so are those that are larger. A few large ones would otherwise make
/// it slow to find the many small ones, as it has to be looked as far back as the largest one is long.
const SIZES: [u64; 3] = [512, Fine::LONGEST, Coarse::LONGEST];

#[derive(Clone, Default)]
struct Kind {
    /// Size and GPU address by place.
    all: BTreeMap<u64, (u32, u64)>,
    /// No buffer is longer than this.
    longest: u64,
}

impl Kind {
    fn touching(&self, from: u64, to: u64) -> impl Iterator<Item = (u64, (u32, u64))> + '_ {
        let start = from.saturating_sub(self.longest).min(to);
        self.all.range(start..to).map(|(&place, &b)| (place, b)).filter(move |(place, b)| from < place + b.0 as u64)
    }
}

#[derive(Clone, Default)]
pub(super) struct Ranges {
    kinds: [Kind; SIZES.len() + 1],
    count: usize,
    sieves: Sieves,
    /// How many were removed that the sieves still know.
    gone: usize,
    /// Goes up when there is something in more places than before.
    pub news: u64,
}

/// What tells quickly that there is nothing.
#[derive(Clone, Default)]
pub(super) struct Sieves {
    /// Where the first two kinds are.
    small: (Coarse, Fine),
    middle: Coarse,
    /// The largest are few enough to look at each, as start and end.
    large: Vec<(u64, u64)>,
}

impl Sieves {
    fn add(&mut self, kind: usize, from: u64, to: u64) {
        match kind {
            0 | 1 => {
                self.small.0.add(from, to);
                self.small.1.add(from, to);
            }
            2 => self.middle.add(from, to),
            _ if !self.large.contains(&(from, to)) => self.large.push((from, to)),
            _ => {}
        }
    }

    /// Adds everything that some ranges have.
    pub fn add_all(&mut self, ranges: &Ranges) {
        for (i, kind) in ranges.kinds.iter().enumerate() {
            kind.all.iter().for_each(|(&place, b)| self.add(i, place, place + b.0 as u64));
        }
    }

    #[inline]
    pub fn may_touch(&self, from: u64, to: u64) -> bool {
        let (coarse, fine) = &self.small;
        coarse.may_touch(from, to) && (!Fine::can_tell(from, to) || fine.may_touch(from, to))
            || self.middle.may_touch(from, to)
            || self.large.iter().any(|l| from < l.1 && l.0 < to)
    }

    pub fn clear(&mut self) {
        self.small.0.clear();
        self.small.1.clear();
        self.middle.clear();
        self.large.clear();
    }
}

impl Ranges {
    pub fn insert(&mut self, place: u64, (size, at): (u32, u64)) {
        let own = SIZES.iter().filter(|&&s| size as u64 > s).count();
        let before = self.get(place).map(|b| b.0);
        if before.is_some_and(|b| b != size) {
            self.take_out(place);
        }
        self.news += (before != Some(size)) as u64;
        let kind = &mut self.kinds[own];
        kind.longest = kind.longest.max(size as u64);
        self.count += kind.all.insert(place, (size, at)).is_none() as usize;
        self.sieves.add(own, place, place + size as u64);
    }

    pub fn get(&self, place: u64) -> Option<(u32, u64)> {
        self.kinds.iter().find_map(|k| k.all.get(&place)).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn iter(&self) -> impl Iterator<Item = (u64, (u32, u64))> + '_ {
        self.kinds.iter().flat_map(|k| k.all.iter()).map(|(&place, &b)| (place, b))
    }

    /// Whether something may be between two places. It is far quicker to know that nothing is.
    pub fn may_touch(&self, from: u64, to: u64) -> bool {
        self.count != 0 && self.sieves.may_touch(from, to)
    }

    /// Whether a buffer of exactly this size starts there.
    pub fn has(&self, place: u64, size: u32) -> bool {
        self.get(place).is_some_and(|b| b.0 == size)
    }

    /// Those that have something between two places, in no order.
    pub fn touching(&self, from: u64, to: u64) -> impl Iterator<Item = (u64, (u32, u64))> + '_ {
        let kinds = if self.may_touch(from, to) { &self.kinds[..] } else { &[] };
        kinds.iter().filter(|k| !k.all.is_empty()).flat_map(move |kind| kind.touching(from, to))
    }

    /// The one that all of a range is in, with its size.
    pub fn holding(&self, place: u64, size: u64) -> Option<(u64, u32)> {
        let mut candidates = self.touching(place, place + size.max(1));
        candidates.find(|&(at, b)| at <= place && place + size <= at + b.0 as u64).map(|(at, b)| (at, b.0))
    }

    fn take_out(&mut self, place: u64) {
        let is_there = self.kinds.iter_mut().any(|k| k.all.remove(&place).is_some());
        self.count -= is_there as usize;
        self.gone += is_there as usize;
    }

    pub fn remove(&mut self, place: u64) {
        self.take_out(place);
        if self.gone > 64 + self.count || self.count == 0 {
            self.gone = 0;
            self.sieves.clear();
            for (i, kind) in self.kinds.iter_mut().enumerate() {
                kind.longest = kind.all.values().map(|b| b.0 as u64).max().unwrap_or(0);
                kind.all.iter().for_each(|(&place, b)| self.sieves.add(i, place, place + b.0 as u64));
            }
        }
    }

    /// All of them, in order.
    pub fn take(&mut self) -> Vec<(u64, (u32, u64))> {
        let mut all: Vec<_> = self.iter().collect();
        *self = Ranges { news: self.news, ..Default::default() };
        all.sort_unstable();
        all
    }
}

#[test]
fn finds_what_is_in_a_part_of_memory() {
    let mut ranges = Ranges::default();
    ranges.insert(100, (50, 1));
    ranges.insert(120, (4, 2));
    ranges.insert(200, (10, 3));
    let touching = |r: &Ranges, from, to| {
        let mut all: Vec<_> = r.touching(from, to).map(|(at, _)| at).collect();
        all.sort();
        all
    };
    assert_eq!(touching(&ranges, 0, 100), []);
    assert_eq!(touching(&ranges, 0, 101), [100]);
    assert_eq!(touching(&ranges, 122, 201), [100, 120, 200]);
    assert_eq!(touching(&ranges, 149, 150), [100]);
    assert_eq!(touching(&ranges, 150, 200), []);
    assert_eq!(ranges.holding(130, 20), Some((100, 50)));
    assert_eq!(ranges.holding(130, 21), None);
    assert!(ranges.has(120, 4) && !ranges.has(120, 5) && !ranges.has(121, 4));
    ranges.insert(150, (20_000, 4));
    assert_eq!(touching(&ranges, 149, 151), [100, 150]);
    assert_eq!(ranges.holding(130, 21), None);
    ranges.insert(150, (10, 4));
    assert_eq!(touching(&ranges, 161, 199), []);
    ranges.remove(150);
    ranges.remove(100);
    assert_eq!(touching(&ranges, 122, 201), [120, 200]);
    assert_eq!(ranges.take().len(), 2);
    assert!(ranges.is_empty());
}
