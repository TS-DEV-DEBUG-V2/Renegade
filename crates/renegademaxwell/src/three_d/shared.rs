// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/shared.rs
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

//! Constants that a job made. They stay with the renderer, which copies them to where programs read them, as waiting
//! until they are in guest memory takes far longer than the draw that needs them.

use rustc_hash::FxHashMap;

use super::*;
use crate::render::Shared;

/// Constants with parts that the renderer has, and what they were put together from.
struct Entry {
    base: Arc<Kept>,
    /// The parts, and when each was made.
    parts: Vec<(Shared, u64)>,
    whole: Arc<Kept>,
    last_use: u64,
}

#[derive(Default)]
pub(super) struct Made {
    /// When a job wrote to a buffer last, by its place.
    times: FxHashMap<u64, u64>,
    clock: u64,
    /// By address, and by how much is there and how much a program can read.
    known: FxHashMap<(u64, u32, u32), Entry>,
}

impl Made {
    /// Remembers that a job is going to write to a buffer.
    pub fn by_job(&mut self, place: u64) {
        self.clock += 1;
        self.times.insert(place, self.clock);
    }

    /// The same for a draw. The renderer may put draws together, so nothing can be copied from this before all are done.
    pub fn by_draw(&mut self, place: u64) {
        self.times.remove(&place);
    }

    /// Constants with these parts, which are the same ones for as long as nothing changes.
    fn whole(&mut self, key: (u64, u32, u32), base: Arc<Kept>, parts: Vec<(Shared, u64)>) -> Arc<Kept> {
        const MOST: usize = 1 << 12;
        const OLD: u64 = 1 << 12;
        self.clock += 1;
        let clock = self.clock;
        if let Some(entry) = self.known.get_mut(&key).filter(|e| Arc::ptr_eq(&e.base, &base) && e.parts == parts) {
            entry.last_use = clock;
            return entry.whole.clone();
        }
        if self.known.len() >= MOST {
            self.known.retain(|_, e| clock - e.last_use < OLD);
        }
        let whole = Arc::new(Kept::with_parts(base.to_vec(), parts.iter().map(|p| p.0).collect()));
        self.known.insert(key, Entry { base, parts, whole: whole.clone(), last_use: clock });
        whole
    }
}

impl ThreeD {
    /// The parts of a range that only the renderer has. `None` if it cannot copy them from there.
    pub(super) fn shared(&self, host: &dyn Host, at: u64, size: u32) -> Option<Vec<(Shared, u64)>> {
        let Some(place) = host.locate(at).filter(|_| size != 0 && self.storage.has_changes()) else { return Some(Vec::new()) };
        if !self.storage.may_touch(place, at, size as u64) {
            return Some(Vec::new());
        }
        if self.storage.later.writes(at, size as u64) {
            return None;
        }
        let end = place + size as u64;
        let mut found = self.storage.touching(place, end);
        found.sort();
        found.dedup();
        if found.is_empty() {
            return Some(Vec::new());
        }
        if found.windows(2).any(|w| w[0].0 + w[0].1.0 as u64 > w[1].0) {
            return None;
        }
        let part = |&(from, (length, address)): &(u64, (u32, u64))| {
            let time = *self.storage.made.times.get(&from)?;
            // The program may have written to it since then.
            if !self.storage.is_right(host, from, address, length) {
                return None;
            }
            let (start, stop) = (from.max(place), (from + length as u64).min(end));
            let part = Shared { place: from, from: (start - from) as u32, to: (start - place) as u32, size: (stop - start) as u32 };
            [part.from, part.to, part.size].iter().all(|v| v % 4 == 0).then_some((part, time))
        };
        found.iter().map(part).collect()
    }

    /// Adds the parts that only the renderer has to some constants.
    pub(super) fn with_shared(&mut self, host: &dyn Host, at: u64, length: u32, base: Arc<Kept>) -> Arc<Kept> {
        match self.shared(host, at, length) {
            Some(parts) if !parts.is_empty() => {
                let key = (at, length, base.len() as u32);
                self.storage.made.whole(key, base, parts)
            }
            _ => base,
        }
    }
}

#[test]
fn constants_stay_the_same_until_a_job_changes_them() {
    let mut made = Made::default();
    let base: Arc<Kept> = Arc::new(vec![7; 16].into());
    let part = Shared { place: 0x100, from: 0, to: 4, size: 8 };
    let first = made.whole((1, 16, 16), base.clone(), vec![(part, 1)]);
    assert_eq!((first.parts(), first[..].len()), (&[part][..], 16));
    assert!(Arc::ptr_eq(&first, &made.whole((1, 16, 16), base.clone(), vec![(part, 1)])));
    assert!(!Arc::ptr_eq(&first, &made.whole((1, 16, 16), base.clone(), vec![(part, 2)])));
    made.by_job(0x100);
    assert!(made.times.contains_key(&0x100));
    made.by_draw(0x100);
    assert!(made.times.is_empty());
}
