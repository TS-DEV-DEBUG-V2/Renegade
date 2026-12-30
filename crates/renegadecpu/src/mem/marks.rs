// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem/marks.rs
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

//! Which pages tell when they are written to, and when that happened last. Whoever wants to know whether something changed
//! remembers a number, and compares it with those of the pages. So a write costs the same however many are interested.

use std::ops::Range;

use rustc_hash::FxHashMap;

const PAGES: u64 = 512;

struct Chunk {
    /// One bit for each page that tells.
    guarded: [u64; PAGES as usize / 64],
    /// When each page changed, and when any of them did.
    changed: [u64; PAGES as usize],
    newest: u64,
}

#[derive(Default)]
pub(super) struct Marks {
    chunks: FxHashMap<u64, Box<Chunk>>,
    /// Goes up with every change.
    now: u64,
    /// How many pages tell.
    count: usize,
}

/// The parts of a range that are in one chunk each, with its number.
fn parts(pages: Range<u64>) -> impl Iterator<Item = (u64, Range<usize>)> {
    let chunks = pages.start / PAGES..pages.end.div_ceil(PAGES).max(pages.start / PAGES);
    chunks.map(move |chunk| {
        let first = chunk * PAGES;
        (chunk, (pages.start.max(first) - first) as usize..(pages.end.min(first + PAGES) - first) as usize)
    })
}

impl Marks {
    /// Everything that changes from now on gets a higher number.
    pub fn now(&self) -> u64 {
        self.now
    }

    pub fn is_guarded(&self, page: u64) -> bool {
        let bit = page % PAGES;
        self.chunks.get(&(page / PAGES)).is_some_and(|c| c.guarded[bit as usize / 64] >> (bit % 64) & 1 != 0)
    }

    pub fn guard(&mut self, pages: Range<u64>) {
        for (chunk, part) in parts(pages) {
            let chunk = self.chunks.entry(chunk).or_insert_with(|| {
                Box::new(Chunk { guarded: [0; PAGES as usize / 64], changed: [0; PAGES as usize], newest: 0 })
            });
            for bit in part {
                let word = &mut chunk.guarded[bit / 64];
                self.count += (*word >> (bit % 64) & 1 == 0) as usize;
                *word |= 1 << (bit % 64);
            }
        }
    }

    /// The pages that would tell of a write to a range. They changed now, and no longer tell.
    pub fn take(&mut self, pages: Range<u64>) -> Vec<u64> {
        let mut hit = Vec::new();
        if self.count == 0 {
            return hit;
        }
        for (number, part) in parts(pages) {
            let Some(chunk) = self.chunks.get_mut(&number) else { continue };
            for bit in part {
                let word = &mut chunk.guarded[bit / 64];
                if *word >> (bit % 64) & 1 == 0 {
                    continue;
                }
                *word &= !(1 << (bit % 64));
                if hit.is_empty() {
                    self.now += 1;
                }
                (chunk.changed[bit], chunk.newest) = (self.now, self.now);
                hit.push(number * PAGES + bit as u64);
            }
        }
        self.count -= hit.len();
        hit
    }

    /// Whether none of the pages changed since `now` was `then`. They had to tell at that time.
    pub fn are_same(&self, pages: Range<u64>, then: u64) -> bool {
        parts(pages).all(|(number, part)| {
            let Some(chunk) = self.chunks.get(&number) else { return false };
            chunk.newest <= then || chunk.changed[part].iter().all(|&at| at <= then)
        })
    }
}

#[test]
fn pages_tell_of_changes() {
    let mut marks = Marks::default();
    let pages = 500..1030;
    marks.guard(pages.clone());
    let then = marks.now();
    assert!(marks.is_guarded(500) && marks.is_guarded(1029) && !marks.is_guarded(1030) && !marks.is_guarded(499));
    assert!(marks.are_same(pages.clone(), then));
    assert_eq!(marks.take(0..500), []);
    assert_eq!(marks.take(1028..1050), [1028, 1029]);
    assert!(!marks.are_same(pages.clone(), then) && marks.are_same(500..1028, then));
    assert_eq!(marks.take(1028..1050), [], "they do not tell twice");
    marks.guard(1028..1029);
    assert!(marks.are_same(500..1029, marks.now()) && !marks.are_same(500..1029, then));
    assert_eq!(marks.take(0..5000).len(), 1028 - 500 + 1);
    assert!(!marks.are_same(4000..4001, marks.now()), "nobody asked about it");
}
