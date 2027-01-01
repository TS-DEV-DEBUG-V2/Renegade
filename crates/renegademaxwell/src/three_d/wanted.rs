// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/wanted.rs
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

//! Results that the program looks at, which it gets without having to ask. Some were only looked at once, such as while a
//! game loads, and bringing them back in every picture costs more than anything else about them. So after a while one is left
//! with the renderer as a test. If the program does look at it, it had to wait once, and the next test is much later.

use rustc_hash::FxHashMap;

struct Habit {
    /// How often it was brought back since the last test, and after how many times there is another.
    times: u32,
    patience: u32,
    /// Whether it is left alone to see if anybody looks.
    is_test: bool,
}

#[derive(Default)]
pub(super) struct Wanted {
    known: FxHashMap<u64, Habit>,
    /// How many looks through all results there were, and when the last test started.
    clock: u64,
    last_test: u64,
}

const PATIENCE: u32 = 60;
/// Looks through all results between two tests, so that the program does not wait for many of them at once.
const PAUSE: u64 = 4;

impl Wanted {
    pub fn has(&self, place: u64) -> bool {
        self.known.get(&place).is_some_and(|h| !h.is_test)
    }

    /// The program looked at a buffer.
    pub fn add(&mut self, place: u64) {
        let habit = self.known.entry(place).or_insert(Habit { times: 0, patience: PATIENCE / 2, is_test: true });
        if habit.is_test {
            *habit = Habit { times: 0, patience: habit.patience.saturating_mul(2), is_test: false };
        }
    }

    /// The results are about to be looked through.
    pub fn next(&mut self) {
        self.clock += 1;
    }

    /// Whether to bring back a buffer that has a new result.
    pub fn brings(&mut self, place: u64) -> bool {
        let Some(habit) = self.known.get_mut(&place).filter(|h| !h.is_test) else { return false };
        habit.times += 1;
        if habit.times < habit.patience || self.clock < self.last_test + PAUSE {
            return true;
        }
        habit.is_test = true;
        self.last_test = self.clock;
        false
    }
}

#[test]
fn what_nobody_looks_at_any_more_stays() {
    let mut wanted = Wanted::default();
    let brought = |wanted: &mut Wanted, place: u64| {
        (0..10_000).take_while(|_| {
            wanted.next();
            wanted.brings(place)
        })
        .count() as u32
    };
    assert!(!wanted.has(1) && !wanted.brings(1));
    wanted.add(1);
    wanted.add(1);
    assert!(wanted.has(1));
    assert_eq!(brought(&mut wanted, 1), PATIENCE - 1);
    // It is left alone from there on.
    assert!(!wanted.has(1) && brought(&mut wanted, 1) == 0);
    // Somebody does need it.
    wanted.add(1);
    assert_eq!(brought(&mut wanted, 1), PATIENCE * 2 - 1);
    // Not two at a time.
    wanted.add(2);
    wanted.add(3);
    let tests = |w: &mut Wanted| {
        w.next();
        [2, 3].into_iter().filter(|&place| w.has(place) && !w.brings(place)).count()
    };
    assert!((0..200).map(|_| tests(&mut wanted)).all(|n| n < 2));
    assert!(!wanted.has(2) && !wanted.has(3));
}
