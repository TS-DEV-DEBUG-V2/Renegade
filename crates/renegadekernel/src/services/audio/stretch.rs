// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/audio/stretch.rs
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


//! Keeps sound together with pictures that come late. Some games stop their music for a moment whenever it is ahead of what
//! they show, which sounds choppy on a computer that misses a picture now and then. For those the sound takes as much longer
//! as the pictures do: one of its waves plays once more where that fits best, so it neither stops nor sounds lower.

use super::STEP;

type Frame = [f32; 2];

/// The states of voices that matter here.
const PLAYS: u8 = 0;
const PAUSES: u8 = 2;

/// Notices programs that stop voices only to wait for their pictures.
#[derive(Clone, Default)]
pub(super) struct Holds {
    since: Option<u64>,
    pub seen: bool,
}

impl Holds {
    /// Nobody opens and closes a menu within so many steps, which are a quarter of a second.
    const SHORT: u64 = 50;

    pub fn note(&mut self, before: u8, after: u8, step: u64) {
        match (before, after) {
            (PLAYS, PAUSES) => self.since = Some(step),
            (PAUSES, PLAYS) => self.seen |= self.since.is_some_and(|since| step - since <= Holds::SHORT),
            _ => {}
        }
    }
}

/// Makes sound longer.
#[derive(Default)]
pub(super) struct Stretch {
    /// Samples that are still to be added.
    owed: usize,
    /// What played last.
    past: Vec<Frame>,
    /// What does not fill a step.
    rest: Vec<Frame>,
}

impl Stretch {
    /// The shortest and the longest piece that plays again: 5 to 20 ms.
    const LEAST: usize = STEP;
    const MOST: usize = STEP * 4;
    /// Whoever is further behind does not play, but loads.
    const LOADS: u64 = 8;

    /// So many refreshes of the screen, with this many samples each, went by without the picture that was due.
    pub fn lose(&mut self, refreshes: u64, samples: usize) {
        if refreshes <= Stretch::LOADS {
            self.owed = (self.owed + refreshes as usize * samples).min(Stretch::LOADS as usize * samples);
        }
    }

    /// Takes the next step of the sound. Returns whole steps to play, and how many samples were added.
    pub fn add(&mut self, step: &[Frame]) -> (Vec<Frame>, usize) {
        let mut out = std::mem::take(&mut self.rest);
        let most = self.owed.min(Stretch::MOST).min(self.past.len());
        let mut added = 0;
        if most >= Stretch::LEAST && step.len() == STEP {
            added = self.best(step, most);
            let again = &self.past[self.past.len() - added..];
            // From what would have come now to what was there before, which then leads to now.
            out.extend(step.iter().zip(again).enumerate().map(|(i, (new, old))| {
                let part = i as f32 / STEP as f32;
                [new[0] + (old[0] - new[0]) * part, new[1] + (old[1] - new[1]) * part]
            }));
            out.extend(&again[STEP..]);
            self.owed -= added;
        }
        out.extend(step);
        self.past.extend(step);
        self.past.drain(..self.past.len().saturating_sub(Stretch::MOST));
        self.rest = out.split_off(out.len() / STEP * STEP);
        (out, added)
    }

    /// How far back the sound was most like what comes now.
    fn best(&self, step: &[Frame], most: usize) -> usize {
        let mono = |f: &Frame| f[0] + f[1];
        let now: Vec<f32> = step.iter().map(mono).collect();
        let past: Vec<f32> = self.past.iter().map(mono).collect();
        let score = |back: usize| {
            let then = &past[past.len() - back..][..STEP];
            let (mut alike, mut power) = (0.0, 1.0);
            for (a, b) in now.iter().zip(then) {
                alike += a * b;
                power += b * b;
            }
            alike / f32::sqrt(power)
        };
        let all = (Stretch::LEAST..=most).map(|back| (score(back), back));
        all.reduce(|a, b| if b.0 >= a.0 { b } else { a }).map_or(Stretch::LEAST, |(_, back)| back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_pauses_are_noticed() {
        let mut holds = Holds::default();
        holds.note(PLAYS, PAUSES, 100);
        holds.note(PAUSES, PLAYS, 400);
        assert!(!holds.seen, "that was a menu");
        holds.note(PLAYS, PAUSES, 500);
        holds.note(PAUSES, PLAYS, 520);
        assert!(holds.seen);
    }

    #[test]
    fn a_tone_gets_longer_and_stays_the_same() {
        // 440 Hz, whose waves do not fit into steps.
        let tone = |i: usize| (i as f32 * 440.0 / 48000.0 * std::f32::consts::TAU).sin() * 10000.0;
        let mut stretch = Stretch::default();
        let (mut out, mut added) = (Vec::new(), 0);
        for step in 0..100 {
            if step % 10 == 5 {
                stretch.lose(1, 800);
            }
            let sound: Vec<Frame> = (0..STEP).map(|i| [tone(step * STEP + i); 2]).collect();
            let (piece, more) = stretch.add(&sound);
            assert_eq!(piece.len() % STEP, 0);
            out.extend(piece);
            added += more;
        }
        assert!(added > 10 * 800 - Stretch::LEAST && added <= 10 * 800, "{added}");
        assert_eq!(out.len(), (100 * STEP + added) / STEP * STEP);
        // No sudden step, and as many waves for each second as before.
        let steepest = out.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(steepest < 700.0, "{steepest}");
        let waves = out.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count() as f32;
        assert!((waves / (out.len() as f32 / 48000.0) - 440.0).abs() < 5.0, "{waves}");
    }

    #[test]
    fn nothing_changes_without_delays() {
        let mut stretch = Stretch::default();
        let sound = [[1.0, 2.0]; STEP];
        stretch.lose(100, 800);
        for _ in 0..8 {
            assert_eq!(stretch.add(&sound), (sound.to_vec(), 0));
        }
    }
}
