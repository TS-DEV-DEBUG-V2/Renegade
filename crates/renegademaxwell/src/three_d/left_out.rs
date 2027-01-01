// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/left_out.rs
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

//! Draws of pictures that nobody will see. Only what is drawn anew for every picture is left out: something that is drawn
//! once has to be there later.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::{address, Host, Registers};

/// The first target, the depth buffer, and which targets are used. Programs use the same memory for several things in one
/// picture, and only some of them come again, so the sizes and formats count too.
type Key = ([u64; 2], [u32; 7]);

fn key(r: &Registers) -> Key {
    ([address(r, 0x200), address(r, 0x3f8)], [r[0x487], r[0x202], r[0x203], r[0x204], r[0x3fa], r[0x48a], r[0x48b]])
}

#[derive(Clone, Copy)]
struct Seen {
    /// How many pictures there had been when it was drawn on last.
    last: u64,
    /// How many times it was drawn on again soon after.
    row: u32,
}

#[derive(Default)]
pub struct LeftOut {
    /// The number of the last picture that was drawn, and how many were.
    drawn: u64,
    count: u64,
    /// What was drawn on. Pictures often take turns with several.
    known: FxHashMap<Key, Seen>,
    /// The last one that was put there, as most draws are where the one before was.
    last: Option<(Key, u64)>,
    /// What draws do here is also needed elsewhere.
    kept: FxHashSet<Key>,
}

/// So many pictures can take turns.
const TURNS: u64 = 4;
/// Something has to come again so many times before it is sure to come once more. Numbers on the screen are drawn when they
/// change, which may happen a few times in a row.
const SURE: u32 = 8;
const MOST_KNOWN: usize = 4096;

impl LeftOut {
    /// Whether a draw or clear does not have to be done.
    pub fn leaves_out(&mut self, r: &Registers, host: &dyn Host) -> bool {
        let (picture, is_left_out) = host.picture();
        let key = key(r);
        if is_left_out {
            return self.known.get(&key).is_some_and(|s| s.row >= SURE && self.count < s.last + TURNS) && !self.kept.contains(&key);
        }
        if self.drawn != picture {
            (self.drawn, self.count) = (picture, self.count + 1);
            if self.known.len() > MOST_KNOWN {
                self.known.clear();
                self.kept.clear();
            }
        }
        if self.last != Some((key, self.count)) {
            self.last = Some((key, self.count));
            let seen = self.known.entry(key).or_insert(Seen { last: self.count, row: 0 });
            let row = match self.count - seen.last {
                0 => seen.row,
                1..=TURNS => seen.row.saturating_add(1),
                _ => 0,
            };
            *seen = Seen { last: self.count, row };
        }
        false
    }

    pub fn keep(&mut self, r: &Registers) {
        self.kept.insert(key(r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct At(u64, bool);

    impl Host for At {
        fn read(&self, _: u64, _: &mut [u8]) -> bool {
            false
        }
        fn write(&mut self, _: u64, _: &[u8]) -> bool {
            false
        }
        fn increment_syncpoint(&mut self, _: u32) {}
        fn time(&self) -> u64 {
            0
        }
        fn picture(&self) -> (u64, bool) {
            (self.0, self.1)
        }
    }

    fn on(target: u32) -> Vec<u32> {
        let mut r = vec![0; 0x2000];
        r[0x201] = target;
        r
    }

    /// Draws on these in some pictures, and gives the number of the next one.
    fn draw(all: &mut LeftOut, targets: &[Vec<u32>], pictures: std::ops::Range<u64>) -> u64 {
        for picture in pictures.clone() {
            for target in targets {
                assert!(!all.leaves_out(target, &At(picture, false)));
            }
        }
        pictures.end
    }

    #[test]
    fn only_what_is_drawn_again_and_again_is_left_out() {
        let mut all = LeftOut::default();
        let next = draw(&mut all, &[on(1), on(2)], 1..12);
        assert!(all.leaves_out(&on(1), &At(next, true)));
        assert!(!all.leaves_out(&on(3), &At(next, true)), "new");
        all.keep(&on(2));
        assert!(!all.leaves_out(&on(2), &At(next, true)));
        let next = draw(&mut all, &[on(4)], next + 1..next + 12);
        assert!(!all.leaves_out(&on(1), &At(next, true)), "a long time ago");
        assert!(all.leaves_out(&on(4), &At(next, true)));
    }

    #[test]
    fn what_changes_now_and_then_is_drawn() {
        let mut all = LeftOut::default();
        let next = draw(&mut all, &[on(1)], 1..3);
        assert!(!all.leaves_out(&on(1), &At(next, true)), "twice is not always");
        // Pictures that take turns with three targets.
        for picture in 10..40 {
            assert!(!all.leaves_out(&on(10 + picture as u32 % 3), &At(picture, false)));
        }
        assert!((10..13).all(|target| all.leaves_out(&on(target), &At(40, true))));
    }

    #[test]
    fn memory_that_is_used_for_something_else_is_drawn_on() {
        let mut all = LeftOut::default();
        let sized = |width, height, format| {
            let mut r = on(1);
            (r[0x202], r[0x203], r[0x204]) = (width, height, format);
            r
        };
        let usual = sized(1280, 720, 0xca);
        let next = draw(&mut all, std::slice::from_ref(&usual), 1..12);
        assert!(all.leaves_out(&usual, &At(next, true)));
        assert!(!all.leaves_out(&sized(128, 128, 0xca), &At(next, true)));
        assert!(!all.leaves_out(&sized(1280, 720, 0xd5), &At(next, true)));
    }
}
