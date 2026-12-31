// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/windows.rs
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

//! Storage buffers that are windows into something larger. A program may let one job after the other work on the same memory,
//! each a little further than the last, so that their buffers only have some parts in common. The renderer knows buffers by
//! where they start, and would have to give one back before it can get the next. So all such windows are one buffer that
//! covers them, and shaders are told that it starts there. As they look for things by address, they do not notice.

use rustc_hash::FxHashMap;

use super::*;

/// Up to this many bytes are put together.
const LONGEST: u64 = 1 << 20;

/// Windows by start and size, with the start and end of what covers them.
#[derive(Default)]
pub(super) struct Windows(FxHashMap<(u64, u32), (u64, u64)>);

/// What covers a range and all buffers that have a part of it. `None` if that is too long.
fn cover(range: (u64, u64), touching: impl Fn(u64, u64) -> Vec<(u64, (u32, u64))>) -> Option<(u64, u64)> {
    let (mut from, mut to) = range;
    loop {
        let grow = |(from, to): (u64, u64), (place, (size, _)): (u64, (u32, u64))| (from.min(place), to.max(place + size as u64));
        let next = touching(from, to).into_iter().fold((from, to), grow);
        if next == (from, to) {
            return Some(next);
        }
        (from, to) = next;
        if to - from > LONGEST {
            return None;
        }
    }
}

impl ThreeD {
    /// Where the buffer starts that has to be used for this one, as address and place, and its size. The others are the
    /// buffers that the same shaders use, as places with sizes. This one is number `own` of them.
    pub(super) fn window(
        &mut self, host: &dyn Host, (at, place, size): (u64, u64, u32), writes: bool, all: &[(u64, u32)], own: usize,
    ) -> (u64, u64, u32) {
        const MOST: usize = 1 << 12;
        let same = (at, place, size);
        let end = place + size as u64;
        let known = self.storage.windows.0.get(&(place, size)).copied();
        if known.is_none() {
            if !self.storage.may_touch(place, at, size as u64) || self.storage.changed.has(place, size) {
                return same;
            }
            let is_outside = |&(from, (length, _)): &(u64, (u32, u64))| from < place || end < from + length as u64;
            let is_cut = writes && self.storage.touching(place, end).iter().any(is_outside);
            if !is_cut && self.storage.changed.get(place).is_none_or(|b| b.0 <= size) {
                return same;
            }
        }
        let Some((from, to)) = cover(known.unwrap_or((place, end)), |from, to| self.storage.touching(from, to)) else {
            self.storage.windows.0.remove(&(place, size));
            return same;
        };
        // Shaders take the first buffer that has an address.
        let is_other = |(i, &(other, length)): (usize, &(u64, u32))| i != own && other < to && from < other + length as u64;
        if all.iter().enumerate().any(is_other) {
            return same;
        }
        // It has to be in one piece for the program as well.
        let Some(start) = at.checked_sub(place - from) else { return same };
        if host.locate(start) != Some(from) || host.locate(at + (to - place) - 1) != Some(to - 1) {
            self.storage.windows.0.remove(&(place, size));
            return same;
        }
        if self.storage.windows.0.len() >= MOST {
            self.storage.windows.0.clear();
        }
        self.storage.windows.0.insert((place, size), (from, to));
        (start, from, (to - from) as u32)
    }
}

#[test]
fn covers_what_windows_have_in_common() {
    let buffers = [(100, 50), (140, 30), (170, 10), (300, 8)];
    let touching = |from: u64, to: u64| {
        let all = buffers.iter().filter(|b| b.0 < to && from < b.0 + b.1 as u64);
        all.map(|b| (b.0, (b.1, 0))).collect::<Vec<_>>()
    };
    assert_eq!(cover((120, 125), touching), Some((100, 170)), "one leads to the next, but not to what only comes after");
    assert_eq!(cover((165, 175), touching), Some((100, 180)));
    assert_eq!(cover((200, 210), touching), Some((200, 210)));
    assert_eq!(cover((0, 10), |_, to| vec![(to - 1, (1 << 16, 0))]), None);
}
