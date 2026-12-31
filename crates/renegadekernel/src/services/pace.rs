// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/pace.rs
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

//! Lets games that are too slow lag instead of slowing down. Many games move everything by the same amount for each picture,
//! so half as many pictures also mean half the speed. If one is behind, the drawing of its next pictures is left out, which
//! gives the time back. The game itself does not notice, and what is on the screen stays there for a moment longer.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// What happens to games that are too slow.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Slow {
    /// They slow down.
    Down,
    /// Pictures are left out where that is sure to help.
    #[default]
    Auto,
    Skip,
}

static CHOSEN: AtomicU8 = AtomicU8::new(Slow::Auto as u8);

/// Chooses it for all games, also for one that runs.
pub fn set_slow(slow: Slow) {
    CHOSEN.store(slow as u8, Ordering::Relaxed);
}

fn chosen() -> Slow {
    match CHOSEN.load(Ordering::Relaxed) {
        0 => Slow::Down,
        1 => Slow::Auto,
        _ => Slow::Skip,
    }
}

/// Whether games that want pictures to stay for so many refreshes may leave some out.
fn may_skip(interval: u32, slow: Slow) -> bool {
    // Games that ask for each refresh often look at the clock, and then nothing would be won.
    slow == Slow::Skip || slow == Slow::Auto && interval >= 2
}

pub fn catches_up(interval: u32) -> bool {
    may_skip(interval, chosen())
}

/// When the screen takes the next picture. All times are numbers of refreshes.
#[derive(Default)]
pub struct Schedule {
    now: u64,
    next: u64,
}

impl Schedule {
    /// As far as a game can be behind and still catch up.
    const MOST: u64 = 6;

    pub fn refresh(&mut self) {
        self.now += 1;
    }

    pub fn is_due(&self) -> bool {
        self.now >= self.next
    }

    /// Refreshes until the next picture's turn, or less than none if that is over. The next refresh is the first.
    pub fn left(&self) -> i64 {
        self.next as i64 - self.now as i64 - 1
    }

    /// A picture that should stay for `interval` had its turn. If it was late, the next one can come sooner to catch up.
    /// Returns how many refreshes are lost for good.
    pub fn passed(&mut self, interval: u32, catches_up: bool) -> u64 {
        let earliest = if catches_up { self.now.saturating_sub(Schedule::MOST) } else { self.now };
        let lost = earliest.saturating_sub(self.next);
        self.next += lost + interval as u64;
        lost
    }
}

/// When a picture should be on the screen, and for how many refreshes it should stay.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub due: Option<Instant>,
    pub interval: u32,
}

const REFRESH: Duration = Duration::from_micros(16_667);

/// Decides which pictures are left out, in the order in which the GPU gets to them.
#[derive(Default)]
pub struct Pace {
    skipped: u32,
    last: Option<Instant>,
    /// Seconds that pictures take which are drawn, and which are not, with how many of these there were.
    drawn: f32,
    left_out: f32,
    count: u32,
    /// Nothing is left out before that, as it did not help.
    rests: Option<Instant>,
}

impl Pace {
    /// No more than this many in a row, or nobody could see what happens.
    const MOST: u32 = 3;
    /// So late is no game that runs, but something that loads.
    const LOADS: Duration = Duration::from_millis(400);
    const REST: Duration = Duration::from_secs(20);

    /// Notes how long the last picture took. Leaving pictures out has to save a good part of the time, or fewer are seen for
    /// nothing.
    fn measure(&mut self, now: Instant) {
        const ENOUGH: u32 = 6;
        const PART: f32 = 0.7;
        let took = self.last.replace(now).map(|last| now.saturating_duration_since(last)).filter(|&t| t < Pace::LOADS);
        let Some(took) = took.map(|t| t.as_secs_f32()) else { return };
        let is_left_out = self.skipped != 0;
        let mean = if is_left_out { &mut self.left_out } else { &mut self.drawn };
        *mean = if *mean == 0.0 { took } else { *mean + (took - *mean) * 0.2 };
        self.count += is_left_out as u32;
        if self.count >= ENOUGH && self.left_out > self.drawn * PART {
            self.rests = Some(now + Pace::REST);
            (self.left_out, self.count) = (0.0, 0);
        }
    }

    /// A picture is done. Returns whether the next one is left out.
    pub fn next(&mut self, now: Instant, turn: Turn) -> bool {
        self.decide(now, turn, chosen())
    }

    fn decide(&mut self, now: Instant, Turn { due, interval }: Turn, slow: Slow) -> bool {
        self.measure(now);
        let late = due.map_or(Duration::ZERO, |due| now.saturating_duration_since(due));
        // The screen waits for a picture that is a little late, and then nothing has to be left out.
        let is_late = late > REFRESH * interval / 2 && late < Pace::LOADS;
        let skips = is_late && self.skipped < Pace::MOST && may_skip(interval, slow) && self.rests.is_none_or(|t| t <= now);
        self.skipped = if skips { self.skipped + 1 } else { 0 };
        skips
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game with `draw` milliseconds for a picture and `skip` for one that is left out, for ten seconds on a screen. Returns
    /// how many percent of its speed it has, and of its pictures are seen.
    fn play(draw: f64, skip: f64, interval: u32, slow: Slow) -> (u32, u32) {
        const TIME: f64 = 1000.0 / 60.0;
        let (start, mut schedule, mut pace) = (Instant::now(), Schedule::default(), Pace::default());
        let at = |ms: f64| start + Duration::from_secs_f64(ms / 1000.0);
        let (mut clock, mut skips, mut seen, mut passed) = (0.0, false, 0, 0);
        while clock < 10_000.0 {
            let next_refresh = schedule.now as f64 * TIME + TIME;
            let due = next_refresh + schedule.left() as f64 * TIME;
            clock += if skips { skip } else { draw };
            let is_seen = !skips;
            // Games before the start are never late.
            let turn = Turn { due: (due >= 0.0).then(|| at(due)), interval };
            skips = pace.decide(at(clock), turn, slow);
            while (schedule.now + 1) as f64 * TIME <= clock {
                schedule.refresh();
            }
            if is_seen {
                while !schedule.is_due() {
                    schedule.refresh();
                    clock = schedule.now as f64 * TIME;
                }
                seen += 1;
            }
            schedule.passed(interval, !is_seen || may_skip(interval, slow));
            passed += 1;
        }
        let whole = 600.0 / interval as f64;
        ((passed as f64 / whole * 100.0).round() as u32, seen * 100 / passed)
    }

    /// How many pictures pass in 60 refreshes, if every fifth one is late by some refreshes.
    fn passes(interval: u32, late: u64, catches_up: bool) -> u32 {
        let (mut schedule, mut count, mut ready) = (Schedule::default(), 0, 0);
        for now in 0..60 {
            if now >= ready && schedule.is_due() {
                schedule.passed(interval, catches_up);
                count += 1;
                ready = if count % 5 == 0 { now + interval as u64 + late } else { 0 };
            }
            schedule.refresh();
        }
        count
    }

    #[test]
    fn pictures_stay_as_long_as_they_should() {
        assert_eq!((passes(1, 0, false), passes(2, 0, false), passes(2, 0, true)), (60, 30, 30));
        assert!(passes(2, 2, false) <= 26);
        assert!(passes(2, 2, true) >= 29);
    }

    #[test]
    fn slow_games_lag_and_keep_their_speed() {
        // Those that are fast enough show everything, but maybe for the start.
        for slow in [Slow::Down, Slow::Auto, Slow::Skip] {
            let (speed, seen) = play(20.0, 10.0, 2, slow);
            assert!((99..=101).contains(&speed) && seen >= 99, "{slow:?} {speed} {seen}");
        }
        let (speed, seen) = play(50.0, 15.0, 2, Slow::Down);
        assert!(speed < 70 && seen == 100, "{speed} {seen}");
        let (speed, seen) = play(50.0, 15.0, 2, Slow::Auto);
        assert!(speed >= 97 && (35..75).contains(&seen), "{speed} {seen}");
        // Only as much as needed.
        let (speed, seen) = play(38.0, 15.0, 2, Slow::Auto);
        assert!(speed >= 97 && seen > 70, "{speed} {seen}");
        let (speed, seen) = play(30.0, 5.0, 1, Slow::Auto);
        assert!(speed < 60 && seen == 100, "may look at the clock: {speed} {seen}");
        assert!(play(30.0, 5.0, 1, Slow::Skip).0 >= 95);
        // Something else than drawing takes the time.
        let (speed, seen) = play(100.0, 90.0, 2, Slow::Auto);
        assert!(speed < 40 && seen > 88, "{speed} {seen}");
        // Too slow for everything, but some pictures are always there.
        let (speed, seen) = play(120.0, 40.0, 2, Slow::Auto);
        assert!(speed > 50 && seen >= 24, "{speed} {seen}");
    }
}
