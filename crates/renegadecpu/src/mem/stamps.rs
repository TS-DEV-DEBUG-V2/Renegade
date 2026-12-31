// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem/stamps.rs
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

//! When each page changed last, for everybody who wants to know, without waiting for anyone. Draws ask this many times, and
//! the program's own threads would be in the way.

use std::ops::Range;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use super::{ADDR_END, PAGE_BITS};

const PAGES: u64 = 512;

struct Chunk {
    /// When each page changed, and when any of them did.
    changed: [AtomicU64; PAGES as usize],
    newest: AtomicU64,
}

pub(super) struct Stamps {
    /// Empty where nobody ever asked.
    chunks: Box<[AtomicPtr<Chunk>]>,
}

/// The parts of a range that are in one chunk each, with its number.
pub(super) fn parts(pages: Range<u64>) -> impl Iterator<Item = (u64, Range<usize>)> {
    let chunks = pages.start / PAGES..pages.end.div_ceil(PAGES).max(pages.start / PAGES);
    chunks.map(move |chunk| {
        let first = chunk * PAGES;
        (chunk, (pages.start.max(first) - first) as usize..(pages.end.min(first + PAGES) - first) as usize)
    })
}

impl Default for Stamps {
    fn default() -> Stamps {
        let count = (ADDR_END >> PAGE_BITS).div_ceil(PAGES);
        Stamps { chunks: (0..count).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect() }
    }
}

impl Stamps {
    fn chunk(&self, number: u64) -> Option<&Chunk> {
        // SAFETY: made by Box::into_raw in `start`, and only taken back in `drop`.
        unsafe { self.chunks.get(number as usize)?.load(Ordering::Acquire).as_ref() }
    }

    /// Gets ready to remember changes there. Only one thread at a time may do this.
    pub fn start(&self, number: u64) {
        if self.chunk(number).is_none() {
            if let Some(place) = self.chunks.get(number as usize) {
                let chunk = Chunk { changed: [const { AtomicU64::new(0) }; PAGES as usize], newest: AtomicU64::new(0) };
                place.store(Box::into_raw(Box::new(chunk)), Ordering::Release);
            }
        }
    }

    pub fn change(&self, number: u64, page: usize, now: u64) {
        if let Some(chunk) = self.chunk(number) {
            chunk.changed[page].store(now, Ordering::Release);
            chunk.newest.store(now, Ordering::Release);
        }
    }

    /// Whether none of the pages changed since the number was `then`. They had to tell at that time.
    pub fn are_same(&self, pages: Range<u64>, then: u64) -> bool {
        parts(pages).all(|(number, part)| {
            let Some(chunk) = self.chunk(number) else { return false };
            let is_old = |at: &AtomicU64| at.load(Ordering::Acquire) <= then;
            is_old(&chunk.newest) || chunk.changed[part].iter().all(is_old)
        })
    }
}

impl Drop for Stamps {
    fn drop(&mut self) {
        for chunk in self.chunks.iter().map(|c| c.load(Ordering::Relaxed)).filter(|c| !c.is_null()) {
            // SAFETY: made by Box::into_raw in `start`, and nobody uses it any more.
            drop(unsafe { Box::from_raw(chunk) });
        }
    }
}
