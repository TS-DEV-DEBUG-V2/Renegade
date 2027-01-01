// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/quiet.rs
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

//! Results that nobody but the GPU looks at. They stay with the renderer, and their pages in guest memory sleep, see
//! `Host::sleep`. If the program does look at one, it gets it then, and from there on it gets that one early: with everything
//! else that is told once results are back, see `later`, for as long as `wanted` says.

use rustc_hash::{FxHashMap, FxHashSet};

use super::*;

const PAGE: u64 = 4096;

#[derive(Default)]
pub(super) struct Quiet {
    /// Buffers that shaders wrote to since they were last looked through, by place.
    fresh: FxHashSet<u64>,
    /// How many of those the program is going to look at.
    waited_for: usize,
    /// Those that sleep, with their sizes.
    asleep: FxHashMap<u64, u32>,
    /// Those that the program looks at.
    wanted: wanted::Wanted,
    /// The picture that results were asked for early in, and how many times.
    early: (u64, u32),
    /// The sizes of those that are listened for.
    heard: FxHashMap<u64, u32>,
}

impl Quiet {
    /// A shader wrote to a buffer.
    pub fn wrote(&mut self, place: u64, size: u32) {
        let is_wanted = self.wanted.has(place, size);
        if is_wanted || self.asleep.get(&place).is_none_or(|&s| s < size) {
            self.waited_for += (self.fresh.insert(place) && is_wanted) as usize;
        }
    }

    /// Whether nobody can have touched a buffer since a shader wrote to it.
    pub fn has(&self, place: u64, size: u32) -> bool {
        self.asleep.get(&place).is_some_and(|&s| s >= size)
    }

    /// Memory has a buffer again.
    pub fn is_back(&mut self, place: u64) {
        self.asleep.remove(&place);
    }

}

impl ThreeD {
    /// Takes the new results that the program has to get, and tells whether it would notice that some are not there yet. The
    /// others may stay where they are.
    pub(super) fn take_wanted(&mut self, host: &mut dyn Host) -> (Vec<(u64, (u32, u64))>, bool) {
        let (mut wanted, mut is_open) = (Vec::new(), false);
        self.storage.quiet.waited_for = 0;
        self.storage.quiet.wanted.next();
        for place in host.touched() {
            if let Some(size) = self.storage.quiet.heard.remove(&place) {
                self.storage.quiet.wanted.add(place, size);
            }
        }
        for place in std::mem::take(&mut self.storage.quiet.fresh) {
            let Some((size, at)) = self.storage.changed.get(place) else { continue };
            let brings = self.storage.quiet.wanted.brings(place, size);
            let is_wanted = brings != wanted::Brings::No;
            let sleeps = host.sleep(at, size as usize, is_wanted);
            if sleeps && brings == wanted::Brings::AndListens {
                host.listen(at, size as usize);
                self.storage.quiet.heard.insert(place, size);
            }
            if sleeps && !is_wanted {
                self.storage.quiet.asleep.insert(place, size);
            } else {
                is_open |= !sleeps;
                self.storage.quiet.asleep.remove(&place);
                self.storage.changed.remove(place);
                wanted.push((place, (size, at)));
            }
        }
        wanted.sort_unstable();
        (wanted, is_open)
    }

    /// Before a draw, when some jobs may be done. The program often waits for their results before it goes on with the next
    /// picture, and the sooner they are asked for, the sooner they are there. Asking ends what the host gets at once, so a
    /// few only count the first times.
    pub(super) fn ask_early(&mut self, host: &mut dyn Host) {
        const ENOUGH: usize = 64;
        const FEW: u32 = 3;
        let quiet = &mut self.storage.quiet;
        if quiet.waited_for == 0 {
            return;
        }
        let picture = host.picture().0;
        if quiet.early.0 != picture {
            quiet.early = (picture, 0);
        }
        if quiet.waited_for >= ENOUGH || quiet.early.1 < FEW {
            quiet.early.1 += 1;
            self.settle_later(host);
        }
    }

    /// The program is about to touch part of guest memory, from start to end, and waits.
    pub fn look(&mut self, host: &mut dyn Host, from: u64, to: u64) {
        let looked = self.storage.touching(from, to);
        looked.iter().for_each(|b| self.storage.quiet.wanted.add(b.0, b.1 .0));
        // The pages do not sleep after this, so all that is in them has to be there.
        self.settle_places(host, &[(from / PAGE * PAGE, to.next_multiple_of(PAGE))]);
    }
}
