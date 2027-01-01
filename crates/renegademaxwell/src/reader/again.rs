// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/reader/again.rs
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

//! Finds draws that are all the same but for the number of their instance. Games draw grass or people that way, thousands of
//! times in a picture, and the other side can do all of them at once.

use super::*;

/// The start of a draw with the kind of its primitives, and what says that it is the next instance.
const BEGIN: usize = 0x586;
const NEXT: u32 = 1 << 26;
/// The number of vertices or indices, which comes last.
const VERTICES: usize = 0x35e;
const INDICES: usize = 0x5f8;
/// Two calls.
const WORDS: usize = 4;

/// Where the last draw is among the orders.
#[derive(Default)]
pub(super) struct Last {
    /// Its two calls, and how many words there were after it.
    calls: [u32; WORDS],
    end: usize,
    /// Where it is counted how often it comes again, if it does.
    count: Option<usize>,
    /// How many words there were after the last start of a draw. Constants can look like one.
    begun: usize,
}

impl Orders {
    /// Looks at a call that was just added.
    #[inline]
    pub(super) fn fold(&mut self, method: usize) {
        match method {
            BEGIN => self.last.begun = self.words.len(),
            VERTICES | INDICES => self.fold_draw(),
            _ => {}
        }
    }

    fn fold_draw(&mut self) {
        let size = self.words.len();
        let Some(start) = size.checked_sub(WORDS).filter(|start| start + WORDS / 2 == self.last.begun) else { return };
        let calls: [u32; WORDS] = self.words[start..].try_into().unwrap();
        if self.last.end != start || self.last.calls != calls {
            self.last = Last { calls, end: size, count: None, begun: 0 };
            return;
        }
        // One that starts anew is no instance.
        let subchannel = (calls[0] >> SUBCHANNEL & 7) as usize;
        if calls[0] != Orders::head(CALL, subchannel, BEGIN) || calls[1] & NEXT == 0 {
            self.last.end = size;
            return;
        }
        self.words.truncate(start);
        match self.last.count {
            Some(count) => self.words[count] += 1,
            None => {
                self.last.count = Some(self.words.len() + 1);
                let method = calls[2] as usize % METHODS;
                let indexed = (method == INDICES) as u32;
                self.words.extend_from_slice(&[Orders::head(END, subchannel, AGAIN), 1, calls[1], calls[3], indexed]);
                self.last.end = self.words.len();
            }
        }
    }
}

/// The same draw so many times, as the next instances of the last one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Again {
    pub subchannel: usize,
    pub times: u32,
    /// The values of both calls.
    pub begin: u32,
    pub size: u32,
    pub indexed: bool,
}

impl Again {
    pub(super) const WORDS: usize = 4;

    pub(super) fn read(subchannel: usize, words: &[u32]) -> Option<Again> {
        let &[times, begin, size, indexed] = words.get(..Again::WORDS)? else { return None };
        Some(Again { subchannel, times, begin, size, indexed: indexed != 0 })
    }

    /// The methods and values of one of them.
    pub fn calls(&self) -> [(usize, u32); 2] {
        [(BEGIN, self.begin), (if self.indexed { INDICES } else { VERTICES }, self.size)]
    }
}

#[test]
fn only_the_same_instances_are_folded() {
    let mut orders = Orders::default();
    let mut draw = |begin: u32, size: u32| {
        orders.call(0, BEGIN, begin);
        orders.call(0, INDICES, size);
    };
    draw(4, 6);
    (0..3).for_each(|_| draw(4, 6));
    (0..5).for_each(|_| draw(4 | NEXT, 6));
    draw(4 | NEXT, 7);
    draw(4 | NEXT, 7);
    orders.set(0, 0x458, 1);
    orders.call(0, BEGIN, 4 | NEXT);
    orders.call(0, INDICES, 7);
    let again = |times, size| Order::Again(Again { subchannel: 0, times, begin: 4 | NEXT, size, indexed: true });
    let pair = |begin, size| [Order::Call(0, BEGIN, begin), Order::Call(0, INDICES, size)];
    let mut right: Vec<Order> = (0..4).flat_map(|_| pair(4, 6)).collect();
    right.extend(pair(4 | NEXT, 6));
    right.push(again(4, 6));
    right.extend(pair(4 | NEXT, 7));
    right.push(again(1, 7));
    right.push(Order::Set(0, 0x458, 1));
    right.extend(pair(4 | NEXT, 7));
    assert_eq!(orders.iter().collect::<Vec<_>>(), right);
}
