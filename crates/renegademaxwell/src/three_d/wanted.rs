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
//! game loads, and bringing them back in every picture costs more than anything else about them. So after a while it is
//! listened whether the program still touches one, and if not, those stay with the renderer. Programs take places for such
//! results in turn, so a habit belongs to all buffers of the same size that are near each other.

use rustc_hash::FxHashMap;

/// Size and part of memory.
type Kind = (u32, u64);

const AREA: u32 = 20;
/// Looks through all results with something of a kind, before it is listened for the first time and for the last times.
const PATIENCE: u32 = 240;
const LONGEST: u32 = 15 * 256;
/// For how many it is listened. Some programs only look at every other picture's results.
const LISTENS: u32 = 48;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Brings {
    No,
    Yes,
    /// It is also of interest whether the program touches it.
    AndListens,
}

struct Habit {
    /// How often something was brought back since the program is known to look at it, and after how many times it is listened.
    times: u32,
    patience: u32,
    /// The last look through all results that counted.
    clock: u64,
    is_wanted: bool,
}

#[derive(Default)]
pub(super) struct Wanted {
    known: FxHashMap<Kind, Habit>,
    /// How many looks through all results there were.
    clock: u64,
}

fn kind(place: u64, size: u32) -> Kind {
    (size, place >> AREA)
}

impl Wanted {
    pub fn has(&self, place: u64, size: u32) -> bool {
        self.known.get(&kind(place, size)).is_some_and(|h| h.is_wanted)
    }

    /// The program looked at a buffer.
    pub fn add(&mut self, place: u64, size: u32) {
        let clock = self.clock;
        let habit = self.known.entry(kind(place, size)).or_insert(Habit { times: 0, patience: PATIENCE / 2, clock, is_wanted: false });
        if !habit.is_wanted {
            renegadelog::count!("results missed by the program", size);
        }
        if !habit.is_wanted || habit.times >= habit.patience {
            *habit = Habit { times: 0, patience: (habit.patience * 2).min(LONGEST), clock, is_wanted: true };
        }
    }

    /// The results are about to be looked through.
    pub fn next(&mut self) {
        self.clock += 1;
    }

    /// Whether to bring back a buffer that has a new result.
    pub fn brings(&mut self, place: u64, size: u32) -> Brings {
        let Some(habit) = self.known.get_mut(&kind(place, size)).filter(|h| h.is_wanted) else { return Brings::No };
        habit.times += (habit.clock != self.clock) as u32;
        habit.clock = self.clock;
        if habit.times < habit.patience {
            return Brings::Yes;
        }
        habit.is_wanted = habit.times < habit.patience + LISTENS;
        if habit.is_wanted { Brings::AndListens } else { Brings::No }
    }
}

#[test]
fn what_nobody_looks_at_any_more_stays() {
    const AT: (u64, u32) = (0x1234_0000, 64);
    let mut wanted = Wanted::default();
    let brought = |wanted: &mut Wanted, what: Brings| {
        (0..100_000)
            .take_while(|_| {
                wanted.next();
                // Several in one look count once.
                wanted.brings(AT.0 + 0x100, AT.1);
                wanted.brings(AT.0, AT.1) == what
            })
            .count() as u32
    };
    assert!(!wanted.has(AT.0, AT.1) && wanted.brings(AT.0, AT.1) == Brings::No);
    wanted.add(AT.0 + 0x8000, AT.1);
    assert!(wanted.has(AT.0, AT.1) && !wanted.has(AT.0, AT.1 * 2) && !wanted.has(AT.0 * 2, AT.1));
    assert_eq!(brought(&mut wanted, Brings::Yes), PATIENCE - 1);
    // Nobody is heard, so it is left alone from there on.
    assert_eq!(brought(&mut wanted, Brings::AndListens), LISTENS - 1);
    assert!(!wanted.has(AT.0, AT.1) && brought(&mut wanted, Brings::Yes) == 0);
    // Somebody does need it, and is heard the next time.
    wanted.add(AT.0, AT.1);
    assert_eq!(brought(&mut wanted, Brings::Yes), PATIENCE * 2 - 1);
    wanted.add(AT.0, AT.1);
    assert_eq!(brought(&mut wanted, Brings::Yes), PATIENCE * 4 - 1);
    (0..20).for_each(|_| {
        wanted.add(AT.0, AT.1);
        assert!(brought(&mut wanted, Brings::Yes) < LONGEST);
    });
}
