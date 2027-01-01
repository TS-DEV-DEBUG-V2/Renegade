// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem/asleep/listen.rs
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

//! Finds out whether the program touches results that it gets anyway. Nobody has to wait for the answer: the pages of a
//! result sleep on after it came, so the first touch is noticed.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::{Asleep, Memory, Results};

/// After this, pages are not kept asleep for it any longer.
const TIME: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct Listen {
    /// Ends by starts, and since when.
    places: BTreeMap<u64, (u64, Instant)>,
    longest: u64,
    /// The starts of those that were touched.
    touched: Vec<u64>,
}

impl Listen {
    fn add(&mut self, from: u64, to: u64, now: Instant) {
        self.longest = self.longest.max(to - from);
        self.places.insert(from, (to, now));
    }

    /// The program touches a range.
    pub fn touch(&mut self, from: u64, to: u64) {
        if self.places.is_empty() {
            return;
        }
        let near = self.places.range(from.saturating_sub(self.longest).min(to)..to);
        let own: Vec<_> = near.filter(|(_, p)| from < p.0).map(|(&start, p)| (start, p.1.elapsed() < TIME)).collect();
        for (start, is_new) in own {
            self.places.remove(&start);
            if is_new {
                self.touched.push(start);
            }
        }
    }

    /// Whether somebody still wants to know about something in a range.
    pub fn has(&mut self, from: u64, to: u64) -> bool {
        if self.places.is_empty() {
            return false;
        }
        let near = self.places.range(from.saturating_sub(self.longest).min(to)..to);
        let own: Vec<_> = near.filter(|(_, p)| from < p.0).map(|(&start, p)| (start, p.1.elapsed() < TIME)).collect();
        for (start, _) in own.iter().filter(|p| !p.1) {
            self.places.remove(start);
        }
        own.iter().any(|p| p.1)
    }
}

impl Results {
    pub(super) fn has_to_sleep(&mut self, from: u64, to: u64) -> bool {
        self.touches(from, to) || self.listen.has(from, to)
    }
}

impl Asleep {
    fn listen(&self, addr: u64, size: u64) {
        self.results().listen.add(addr, addr + size, Instant::now());
    }
}

impl Memory {
    /// Notes the next touch of a result that sleeps.
    pub fn listen(&self, addr: u64, size: u64) {
        self.tables.asleep.listen(addr, size);
    }

    /// The starts of all ranges that were touched since the last time.
    pub fn touched(&self) -> Vec<u64> {
        std::mem::take(&mut self.tables.asleep.results().listen.touched)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Perm;

    #[test]
    fn touches_are_noticed_after_the_result_came() {
        const BASE: u64 = 0x10_0000;
        let mem = Memory::new();
        mem.map(BASE, 0x4000, Perm::RW, 0).unwrap();
        if !mem.sleep(BASE + 0x100, 0x40, true) {
            return;
        }
        assert!(mem.sleep(BASE + 0x200, 0x40, true));
        mem.listen(BASE + 0x100, 0x40);
        mem.listen(BASE + 0x200, 0x40);
        mem.write_result(BASE + 0x100, &[7; 0x40]).unwrap();
        mem.is_back(BASE + 0x100, 0x40);
        mem.is_back(BASE + 0x200, 0x40);
        assert!(mem.touched().is_empty());
        // What is next to them does not count, and does not wake the page.
        for _ in 0..5 {
            assert_eq!(mem.read(BASE + 0x180), Ok([0u8; 4]));
        }
        assert!(mem.touched().is_empty());
        assert_eq!(mem.read(BASE + 0x104), Ok([7u8; 4]));
        assert_eq!(mem.touched(), [BASE + 0x100]);
        assert_eq!(mem.read(BASE + 0x104), Ok([7u8; 4]));
        assert!(mem.touched().is_empty());
        // Nobody waits for the other one for ever.
        std::thread::sleep(TIME);
        assert_eq!(mem.read(BASE + 0x204), Ok([0u8; 4]));
        assert!(mem.touched().is_empty());
    }
}
