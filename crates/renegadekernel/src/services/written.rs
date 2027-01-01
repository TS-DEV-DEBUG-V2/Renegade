// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/written.rs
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

//! Remembers where the GPU wrote to memory itself. While it follows one list of commands nobody else changes what it uses, so
//! what it read before is still right if it did not write there.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The last write to each part of memory, by number. Each place stands for many parts, which at worst are read again for
/// nothing.
struct Table<const PLACES: usize, const BITS: u32>(Box<[AtomicU64]>);

impl<const PLACES: usize, const BITS: u32> Default for Table<PLACES, BITS> {
    fn default() -> Self {
        Table((0..PLACES).map(|_| AtomicU64::new(0)).collect())
    }
}

impl<const PLACES: usize, const BITS: u32> Table<PLACES, BITS> {
    /// The places for a range that is not empty.
    fn places(&self, at: u64, size: u64) -> impl Iterator<Item = &AtomicU64> {
        let (first, last) = (at >> BITS, (at + size - 1) >> BITS);
        (first..=last).take(PLACES).map(|part| &self.0[part as usize % PLACES])
    }

    fn add(&self, at: u64, size: u64, number: u64) {
        self.places(at, size).for_each(|place| place.store(number, Relaxed));
    }

    fn may_touch(&self, at: u64, size: u64, since: u64) -> bool {
        self.places(at, size).any(|place| place.load(Relaxed) > since)
    }
}

#[derive(Default)]
pub(super) struct Written {
    count: AtomicU64,
    /// Answers most questions, and always stays in the processor's cache.
    coarse: Table<{ 1 << 11 }, 16>,
    /// Programs write constants next to others that stay.
    fine: Table<{ 1 << 16 }, 8>,
}

impl Written {
    pub fn count(&self) -> u64 {
        self.count.load(Relaxed)
    }

    pub fn add(&self, at: u64, size: u64) {
        if size == 0 {
            return;
        }
        let number = self.count() + 1;
        self.count.store(number, Relaxed);
        self.coarse.add(at, size, number);
        self.fine.add(at, size, number);
    }

    /// Whether one of the writes after the first `since` may have been to a range.
    pub fn may_touch(&self, at: u64, size: u64, since: u64) -> bool {
        size != 0 && self.count() != since && self.coarse.may_touch(at, size, since) && self.fine.may_touch(at, size, since)
    }
}

#[test]
fn writes_are_found_again() {
    let written = Written::default();
    written.add(0x1000, 0x10);
    let since = written.count();
    assert!(written.may_touch(0x1000, 4, 0) && !written.may_touch(0x1000, 4, since));
    written.add(0x20fc, 8);
    assert!(written.may_touch(0x2000, 0x100, since) && written.may_touch(0x2100, 1, since));
    assert!(!written.may_touch(0x1f00, 0x100, since) && !written.may_touch(0x2200, 0x100, since));
    assert!(!written.may_touch(0x2000, 0, since));
    written.add(0x100_0000, 1 << 24);
    assert!(written.may_touch(0x5000, 4, since) && !written.may_touch(0x5000, 4, written.count()));
}
