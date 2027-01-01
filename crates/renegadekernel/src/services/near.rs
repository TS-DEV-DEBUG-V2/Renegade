// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/near.rs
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

//! Where the GPU found its addresses lately. Draws look at the same places again and again, and the map of all of them is
//! large.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use super::nv::Space;

/// GPU addresses from the first one up to the second one, and what is added to get guest addresses.
type Piece = (u64, u64, u64);

const ENTRIES: usize = 1024;
const BITS: u32 = 13;

pub(super) struct Near {
    pieces: [Cell<Piece>; ENTRIES],
    /// Whose addresses these are. Nobody changes it, as there is a new one when something is mapped or unmapped.
    space: RefCell<Option<Arc<Space>>>,
}

impl Default for Near {
    fn default() -> Near {
        Near { pieces: [const { Cell::new((0, 0, 0)) }; ENTRIES], space: RefCell::default() }
    }
}

impl Near {
    /// For these addresses. Forgets everything if it was for others before.
    pub fn of(&self, space: &Arc<Space>) -> &Near {
        let mut known = self.space.borrow_mut();
        if !known.as_ref().is_some_and(|known| Arc::ptr_eq(known, space)) {
            *known = Some(space.clone());
            self.pieces.iter().for_each(|p| p.set((0, 0, 0)));
        }
        self
    }

    fn entry(&self, at: u64) -> &Cell<Piece> {
        let page = at >> BITS;
        &self.pieces[(page ^ page >> 10) as usize % ENTRIES]
    }

    /// The guest address of a range, if all of it is known to be in one piece.
    #[inline]
    pub fn find(&self, at: u64, size: u64) -> Option<u64> {
        let (start, end, add) = self.entry(at).get();
        (at >= start && at < end && size <= end - at).then(|| at.wrapping_add(add))
    }

    /// Remembers a mapping that has this address in it.
    pub fn add(&self, at: u64, start: u64, end: u64, to: u64) {
        self.entry(at).set((start, end, to.wrapping_sub(start)));
    }
}

#[test]
fn finds_only_what_is_all_there() {
    let near = Near::default();
    assert_eq!(near.find(0, 0), None);
    near.add(0x5_1000, 0x5_0000, 0x5_2000, 0x1000);
    assert_eq!(near.find(0x5_1000, 0x1000), Some(0x2000));
    assert_eq!(near.find(0x5_1000, 0x1001), None);
    assert_eq!(near.find(0x5_2000, 0), None);
    assert_eq!(near.find(0x4_ffff, 1), None);
    near.add(0x5_3000, 0x5_3000, 0x5_4000, 0);
    assert_eq!((near.find(0x5_1000, 1), near.find(0x5_3000, 1)), (Some(0x2000), Some(0)));
    near.add(0x5_0000, 0x5_0000, 0x5_1000, 0);
    assert_eq!(near.find(0x5_1000, 1), None);
}
