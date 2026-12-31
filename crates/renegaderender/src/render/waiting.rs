// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/waiting.rs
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

//! What waits to be built, in the order in which it is needed.

use std::collections::VecDeque;

pub(super) struct Waiting<T> {
    /// What the game asked for while it runs.
    new: VecDeque<T>,
    /// What it needed the last time, which it may not need for a while.
    known: VecDeque<T>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Need {
    New,
    Known,
}

impl<T> Default for Waiting<T> {
    fn default() -> Waiting<T> {
        Waiting { new: VecDeque::new(), known: VecDeque::new() }
    }
}

impl<T> Waiting<T> {
    pub fn add(&mut self, one: T, need: Need) {
        match need {
            Need::New => self.new.push_back(one),
            Need::Known => self.known.push_back(one),
        }
    }

    pub fn next(&mut self) -> Option<T> {
        self.new.pop_front().or_else(|| self.known.pop_front())
    }

    /// Puts one before all others, if it still waits.
    pub fn hurry(&mut self, is_it: impl Fn(&T) -> bool) {
        let take = |list: &mut VecDeque<T>| list.iter().position(&is_it).and_then(|place| list.remove(place));
        if let Some(one) = take(&mut self.new).or_else(|| take(&mut self.known)) {
            self.new.push_front(one);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.new.is_empty() && self.known.is_empty()
    }

    pub fn clear(&mut self) {
        self.new.clear();
        self.known.clear();
    }
}

#[test]
fn what_is_needed_comes_first() {
    let mut waiting = Waiting::default();
    let all = [(1, Need::Known), (2, Need::Known), (3, Need::Known), (4, Need::New), (5, Need::New)];
    for (one, need) in all {
        waiting.add(one, need);
    }
    waiting.hurry(|&one| one == 3);
    waiting.hurry(|&one| one == 9);
    let order: Vec<_> = std::iter::from_fn(|| waiting.next()).collect();
    assert_eq!(order, [3, 4, 5, 1, 2]);
    assert!(waiting.is_empty());
}
