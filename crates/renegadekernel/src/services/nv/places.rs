// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/nv/places.rs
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

//! Finding room in a GPU address space. Large games have thousands of mappings one after another, and walking past all of
//! them for each new one takes long, while every other thread waits for the kernel.

use super::*;

/// Where the search for a size may start: nothing before that place has room for it.
#[derive(Clone, Default)]
pub struct Places(Vec<(Wanted, u64)>);

/// Size, alignment, and whether it is for big pages.
type Wanted = (u64, u64, bool);

/// Games ask for the same few sizes again and again.
const MOST: usize = 64;

impl Places {
    fn start(&self, wanted: Wanted, otherwise: u64) -> u64 {
        self.0.iter().find(|p| p.0 == wanted).map_or(otherwise, |p| p.1)
    }

    fn found(&mut self, wanted: Wanted, at: u64) {
        match self.0.iter_mut().find(|p| p.0 == wanted) {
            Some(place) => place.1 = at,
            None => {
                if self.0.len() >= MOST {
                    self.0.remove(0);
                }
                self.0.push((wanted, at));
            }
        }
    }

    /// There may be room from here on again.
    fn freed(&mut self, from: u64) {
        self.0.iter_mut().for_each(|p| p.1 = p.1.min(from));
    }
}

impl Space {
    /// The first place with enough room.
    pub(super) fn find(&mut self, size: u64, page: u64, align: u64) -> Option<u64> {
        let is_big = page > SMALL_PAGE;
        let (start, end) = if is_big { BIG_AREA } else { SMALL_AREA };
        let align = align.max(page).checked_next_power_of_two()?;
        let wanted = (size, align, is_big);
        let mut at = self.places.start(wanted, start).max(start).checked_next_multiple_of(align)?;
        loop {
            let last = at.checked_add(size).filter(|&e| e <= end)?;
            match self.end_of_last(last).filter(|&taken| taken > at) {
                Some(next) => at = next.checked_next_multiple_of(align)?,
                None => {
                    self.places.found(wanted, at);
                    return Some(at);
                }
            }
        }
    }

    /// Where the last of everything that starts before a place ends.
    fn end_of_last(&self, before: u64) -> Option<u64> {
        let reserved = self.reserved.range(..before).next_back().map(|(s, size)| s + size);
        reserved.max(self.mappings.range(..before).next_back().map(|(s, m)| s + m.size))
    }

    /// Something that started here is gone. The room can begin earlier, where what is before it ends.
    pub(super) fn is_free(&mut self, from: u64) {
        let before = self.end_of_last(from).unwrap_or(0);
        self.places.freed(before.min(from));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_places_are_those_that_a_whole_search_finds() {
        let mut space = Space::default();
        let mut random = 7u64;
        let mut next = |most: u64| {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (random >> 33) % most
        };
        let mut used = Vec::new();
        for _ in 0..4000 {
            match next(5) {
                0 | 1 if !used.is_empty() => {
                    let at: u64 = used.swap_remove(next(used.len() as u64) as usize);
                    if space.reserved.remove(&at).is_some() {
                        space.is_free(at);
                    }
                    // Sometimes only a part of it goes.
                    space.unmap(at + next(2) * SMALL_PAGE, SMALL_PAGE * 3);
                }
                kind => {
                    let (size, page) = (SMALL_PAGE * (1 + next(6)), [SMALL_PAGE, BIG_PAGE][next(2) as usize]);
                    let align = page << next(3);
                    let expected = Space { places: Places::default(), ..space.clone() }.find(size, page, align);
                    let at = space.find(size, page, align);
                    assert_eq!(at, expected);
                    let at = at.unwrap();
                    if kind == 4 {
                        space.reserved.insert(at, size);
                    } else {
                        space.map(at, Mapping { size, address: 0x1000 });
                    }
                    used.push(at);
                }
            }
        }
    }
}
