// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/worth.rs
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

//! Decides whether to watch a part of guest memory. A watch costs a call to the host's system, and another one plus a fault
//! once the program writes there. For what is small or changes all the time, it is cheaper to read it again each time.

/// What a watch costs until something was written there, in about as many cycles.
const WATCH: i64 = 40_000;
/// What is saved if there is no need to read so many bytes again.
fn reading(size: usize) -> i64 {
    1_500 + size as i64
}

const FIRST_PAUSE: u32 = 32;
const LONGEST_PAUSE: u32 = 2048;

/// Keeps count for one range.
#[derive(Clone, Copy, Debug)]
pub(super) struct Worth {
    /// What watches saved, less what they cost.
    saved: i64,
    /// For how many more writes it is not watched, and for how many the next time.
    pause: u32,
    next: u32,
}

impl Default for Worth {
    /// For something that is watched for the first time.
    fn default() -> Worth {
        Worth { saved: WATCH, pause: 0, next: FIRST_PAUSE }
    }
}

impl Worth {
    /// A watch told that nothing changed.
    pub fn saved(&mut self, size: usize) {
        const MOST: i64 = WATCH * 4;
        self.saved = (self.saved + reading(size)).min(MOST);
        if self.saved == MOST {
            self.next = FIRST_PAUSE;
        }
    }

    /// Something has to be read again. Returns whether to watch it from now on.
    pub fn again(&mut self) -> bool {
        if self.pause != 0 {
            self.pause -= 1;
            return false;
        }
        self.saved -= WATCH;
        if self.saved < 0 {
            // Enough for one more try after that.
            self.saved = WATCH;
            self.pause = self.next;
            self.next = (self.next * 2).min(LONGEST_PAUSE);
            return false;
        }
        true
    }
}

#[test]
fn only_what_stays_is_watched() {
    let watches = |size: usize, hits: u32| {
        let mut worth = Worth::default();
        let mut is_watched = true;
        (0..10_000)
            .filter(|_| {
                if is_watched {
                    (0..hits).for_each(|_| worth.saved(size));
                }
                is_watched = worth.again();
                is_watched
            })
            .count()
    };
    // Small things that change each time, and large ones that hardly do.
    assert!(watches(256, 0) < 20 && watches(4096, 2) < 40);
    assert_eq!((watches(1 << 20, 1), watches(4096, 10)), (10_000, 10_000));
}
