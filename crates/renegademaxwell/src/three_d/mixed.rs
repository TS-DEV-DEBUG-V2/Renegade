// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/mixed.rs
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

//! Storage buffers that have parts in other ones. Programs often fill many small buffers next to each other, and then read
//! all of them as a large one. The renderer copies the small ones into the large one, as bringing them back to guest memory
//! first would mean to wait for the host each time.

use rustc_hash::FxHashMap;

use super::*;
use crate::render::Shared;

/// Parts of a buffer that come from others, and when those were made.
type Parts = Vec<(Shared, u64)>;

#[derive(Default)]
pub(super) struct Mixed {
    /// What buffers were put together from last, by place.
    known: FxHashMap<u64, Parts>,
}

impl Mixed {
    /// Which parts have to be copied. None, if they are there already.
    pub fn new_parts(&mut self, place: u64, parts: Parts, has_all: bool) -> Vec<Shared> {
        let is_known = has_all && self.known.get(&place).is_some_and(|k| *k == parts);
        let new = if is_known { Vec::new() } else { parts.iter().map(|p| p.0).collect() };
        if parts.is_empty() { self.known.remove(&place) } else { self.known.insert(place, parts) };
        new
    }

    /// Something else was put in a buffer.
    pub fn forget(&mut self, place: u64) {
        self.known.remove(&place);
    }
}

impl ThreeD {
    /// The parts of a buffer that only the renderer has, in other buffers. `None` if they have to come back first.
    pub(super) fn parts_of(&self, host: &dyn Host, at: u64, place: u64, size: u32, writes: bool) -> Option<Parts> {
        let end = place + size as u64;
        if writes {
            // The new contents replace those of the others, which must not be more than that.
            let is_inside = |&(from, (length, _)): &(u64, (u32, u64))| place <= from && from + length as u64 <= end;
            if !self.storage.touching(place, end).iter().all(is_inside) {
                return None;
            }
        }
        // The renderer knows buffers by their places, and one can only get larger there without losing something.
        if self.storage.changed.get(place).is_some_and(|b| b.0 > size) {
            return None;
        }
        self.shared(host, at, size)
    }
}

#[test]
fn parts_are_copied_once() {
    let mut mixed = Mixed::default();
    let part = Shared { place: 0x100, from: 0, to: 4, size: 8 };
    assert_eq!(mixed.new_parts(1, vec![(part, 5)], true), [part]);
    assert_eq!(mixed.new_parts(1, vec![(part, 5)], true), []);
    assert_eq!(mixed.new_parts(1, vec![(part, 5)], false), [part], "the program wrote to it");
    assert_eq!(mixed.new_parts(1, vec![(part, 6)], true), [part]);
    mixed.forget(1);
    assert_eq!(mixed.new_parts(1, vec![(part, 6)], true), [part]);
    assert_eq!(mixed.new_parts(1, vec![], true), []);
}
