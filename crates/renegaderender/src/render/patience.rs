// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/patience.rs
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

//! What to do with something whose shader is not compiled yet. Waiting for it stops the game, and leaving it out makes a hole in
//! the picture. That is no problem where the same picture is drawn again a moment later, but some are only drawn once,
//! like the ground from far away or the picture in a menu, and would stay wrong.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::builder::{Builder, Slot};
use crate::tweaks::NewShaders;

/// How long one picture waits in all before it goes on without something. Small shaders are done until then.
const MOST_WAITING: Duration = Duration::from_millis(5);
/// How many pictures in a row have to draw on something before the next one is sure to come. A few take turns.
const SURE: u32 = 8;
const MOST_APART: u64 = 3;

#[derive(Clone, Copy)]
struct Seen {
    last: u64,
    /// How many pictures in a row.
    row: u32,
}

#[derive(Default)]
pub(super) struct Patience {
    picture: u64,
    waited: Duration,
    /// What was drawn on, by its address.
    seen: HashMap<u64, Seen>,
}

impl Patience {
    /// The number of this picture.
    pub fn picture(&self) -> u32 {
        self.picture as u32
    }

    pub fn next_picture(&mut self) {
        const OFTEN: u64 = 600;
        self.picture += 1;
        self.waited = Duration::ZERO;
        if self.picture % OFTEN == 0 {
            let now = self.picture;
            self.seen.retain(|_, seen| now - seen.last <= MOST_APART);
        }
    }

    /// Notes that something is drawn on these. Returns whether all of them are drawn on again and again.
    pub fn is_usual(&mut self, all: impl Iterator<Item = u64>) -> bool {
        let now = self.picture;
        all.fold(true, |usual, at| {
            let seen = self.seen.entry(at).or_insert(Seen { last: now, row: 0 });
            let apart = now - seen.last;
            if apart != 0 {
                *seen = Seen { last: now, row: if apart <= MOST_APART { seen.row.saturating_add(1) } else { 0 } };
            }
            usual & (seen.row >= SURE)
        })
    }

    /// Whether a draw can be sent now. This may take a while. `can_miss` tells that the picture may do without it once.
    pub fn is_ready(&mut self, builder: &Builder, slot: &Slot, can_miss: bool) -> bool {
        if !builder.is_missing(slot) {
            return builder.get(slot).is_some();
        }
        match crate::tweaks::new_shaders() {
            NewShaders::Skip => return false,
            NewShaders::Smart if can_miss => {}
            _ => return builder.get(slot).is_some(),
        }
        const STEP: Duration = Duration::from_micros(300);
        let start = Instant::now();
        builder.hurry(slot);
        while builder.is_missing(slot) {
            if self.waited + start.elapsed() >= MOST_WAITING {
                self.waited = MOST_WAITING;
                return false;
            }
            std::thread::sleep(STEP);
        }
        self.waited += start.elapsed();
        builder.get(slot).is_some()
    }
}

#[test]
fn only_what_is_drawn_again_and_again_is_usual() {
    let mut patience = Patience::default();
    for i in 0..20 {
        patience.next_picture();
        // One all the time, one every other time, and one that comes now and then.
        assert_eq!(patience.is_usual([1].into_iter()), i >= SURE);
        if i % 2 == 0 {
            assert_eq!(patience.is_usual([2].into_iter()), i / 2 >= SURE);
        }
        if i % 6 == 0 {
            assert!(!patience.is_usual([1, 3].into_iter()));
        }
    }
    for _ in 0..=MOST_APART {
        patience.next_picture();
    }
    assert!(!patience.is_usual([1].into_iter()), "it was away for too long");
}
