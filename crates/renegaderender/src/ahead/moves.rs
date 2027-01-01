// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/ahead/moves.rs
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

//! Which surfaces were drawn on lately. Programs look at the same few textures in hundreds of draws, and some of them are made
//! of dozens of surfaces, such as the reflections of a place. As long as none of those changed, nothing has to be done for them.

use std::sync::atomic::{AtomicU64, Ordering};

/// Goes on with the next renderer, so that no time is the same for two.
static CLOCK: AtomicU64 = AtomicU64::new(1);
/// Anything older counts as unknown.
const MOST: usize = 256;

pub(super) struct Moves {
    /// Nothing is known about what happened before.
    since: u64,
    now: u64,
    /// Each surface once, with the time when something last happened to it. The newest is the last.
    recent: Vec<(u64, u64)>,
}

impl Default for Moves {
    fn default() -> Moves {
        let now = CLOCK.fetch_add(1, Ordering::Relaxed);
        Moves { since: now, now, recent: Vec::with_capacity(MOST + 1) }
    }
}

impl Moves {
    /// Something was drawn on a surface, or it came or went.
    pub fn touch(&mut self, at: u64) {
        self.now = CLOCK.fetch_add(1, Ordering::Relaxed);
        if let Some(last) = self.recent.last_mut().filter(|last| last.0 == at) {
            last.1 = self.now;
            return;
        }
        if let Some(known) = self.recent.iter().rposition(|r| r.0 == at) {
            self.recent.remove(known);
        }
        self.recent.push((at, self.now));
        if self.recent.len() > MOST {
            self.since = self.recent.remove(0).1;
        }
    }

    pub fn now(&self) -> u64 {
        self.now
    }

    /// Whether certainly nothing happened to any surface in part of memory after a time.
    pub fn is_still(&self, at: u64, size: u64, time: u64) -> bool {
        let end = at.saturating_add(size);
        time >= self.since && self.recent.iter().rev().take_while(|r| r.1 > time).all(|r| r.0 < at || r.0 >= end)
    }
}

#[test]
fn only_what_was_touched_moved() {
    let mut moves = Moves::default();
    assert!(!moves.is_still(0, 100, 0), "another renderer may have been there");
    moves.touch(0x100);
    let time = moves.now();
    assert!(moves.is_still(0x100, 0x100, time));
    moves.touch(0x200);
    assert!(moves.is_still(0x100, 0x100, time) && !moves.is_still(0x100, 0x101, time) && !moves.is_still(0x200, 1, time));
    moves.touch(0x100);
    assert!(!moves.is_still(0x100, 0x100, time) && moves.is_still(0x100, 0x100, moves.now()));
    assert_eq!(moves.recent.len(), 2);
    (0..MOST as u64).for_each(|i| moves.touch(0x1000 + i));
    assert!(!moves.is_still(0, 1, time), "that is too long ago");
}
