// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/counters.rs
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

//! What the GPU counts while it draws, and draws that depend on it. Programs ask how much of an object could be seen, and
//! leave it out if that is nothing.
//!
//! The host only knows that some time later, and waiting for it would cost far more than it saves. So a report first says
//! that everything was seen, and is corrected as soon as the host knows better. Whoever looks too early draws too much, and
//! never too little.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{address, release, Host, Registers};

/// Registers of the area that is drawn on, and of what a draw consists of.
const AREA: usize = 0x300;
const TOPOLOGY: usize = 0x586;
/// Address and kind of the condition for draws.
const CONDITION: usize = 0x554;
/// Starts a count over.
pub const RESET: usize = 0x54c;

/// Something that decides about later reports.
enum Event {
    /// Draws that were counted together, with how many samples they have if they were seen.
    Group(u64, u64),
    Reset,
    /// Where a count was put, how many bytes, and what it says now.
    Report { at: u64, size: usize, value: u64 },
}

#[derive(Default)]
pub struct Counters {
    /// Whether anybody ever asked for samples.
    is_wanted: bool,
    /// The number of the draws that are counted together now, and their samples.
    group: u64,
    in_group: u64,
    /// What is not corrected yet, and the right count before that.
    events: VecDeque<Event>,
    right: u64,
    samples: u64,
    vertices: u64,
    primitives: u64,
}

/// How many primitives there are at most.
fn primitives(topology: u32, vertices: u64) -> u64 {
    match topology & 0xffff {
        0 => vertices,
        1 => vertices / 2,
        2 => vertices,
        3 => vertices.saturating_sub(1),
        4 => vertices / 3,
        5 | 6 | 9 => vertices.saturating_sub(2),
        7 => vertices / 4,
        8 => vertices.saturating_sub(2) / 2,
        10 => vertices / 4,
        11 => vertices.saturating_sub(3),
        12 => vertices / 6,
        13 => vertices.saturating_sub(4) / 2,
        _ => 1,
    }
}

const RELEASE: u32 = 0;
const COUNTER: u32 = 2;

/// Whether that counter is the one of samples that were seen. There is one of 32 bits, and one of 64 bits that newer
/// programs use to find out which objects are hidden.
fn is_samples(counter: u32) -> bool {
    matches!(counter, 2 | 0x15)
}

/// The payload of a report that only says that everything before it is done, and when. Programs measure time with
/// reports that count something unknown here.
pub fn signal(r: &Registers, value: u32) -> Option<u64> {
    match (value & 3, value >> 23 & 0x1f) {
        (RELEASE, _) => Some(r[0x6c2] as u64),
        (COUNTER, 1..=3 | 5 | 0x12 | 0x15) => None,
        (COUNTER, _) => Some(0),
        _ => None,
    }
}

/// Whether everything that shaders wrote has to be in memory before a report. Those that count samples do not look at it,
/// and programs ask for thousands of them in each picture.
pub fn has_to_wait(r: &Registers, value: u32) -> bool {
    signal(r, value).is_none() && !(value & 3 == COUNTER && is_samples(value >> 23 & 0x1f))
}

impl Counters {
    pub fn add(&mut self, r: &Registers, vertices: u32) {
        let (w, h) = (r[AREA] >> 16, r[AREA + 1] >> 16);
        let samples = (w as u64 * h as u64).max(1);
        self.samples += samples;
        self.in_group += samples;
        self.vertices += vertices as u64;
        self.primitives += primitives(r[TOPOLOGY], vertices as u64);
    }

    pub fn reset(&mut self, host: &mut dyn Host, which: u32) {
        const SAMPLES: u32 = 1;
        const PRIMITIVES: u32 = 0x12;
        match which {
            SAMPLES => {
                if self.is_wanted {
                    if let Some(renderer) = host.renderer().filter(|_| self.group != 0) {
                        renderer.end_count(self.group);
                        self.events.push_back(Event::Group(self.group, 0));
                    }
                    self.events.push_back(Event::Reset);
                }
                (self.samples, self.group, self.in_group) = (0, 0, 0);
            }
            PRIMITIVES => self.primitives = 0,
            _ => {}
        }
    }

    /// The number for a draw now. 0 if nobody asks for counts.
    pub fn group(&mut self) -> u64 {
        // Several of these can use the same renderer.
        static LAST: AtomicU64 = AtomicU64::new(0);
        if self.is_wanted && self.group == 0 {
            self.group = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        }
        self.group
    }

    fn report_samples(&mut self, host: &mut dyn Host, at: u64, size: usize) {
        const MOST_EVENTS: usize = 1 << 16;
        let Some(renderer) = host.renderer().filter(|r| r.can_count()) else { return };
        // Until the first report, draws were not counted.
        if !self.is_wanted {
            self.is_wanted = true;
            self.right = self.samples;
        } else if self.group != 0 {
            renderer.end_count(self.group);
            self.events.push_back(Event::Group(self.group, self.in_group));
        } else {
            // Draws that never got to the host.
            self.right_later(self.in_group);
        }
        (self.group, self.in_group) = (0, 0);
        if self.events.len() < MOST_EVENTS {
            self.events.push_back(Event::Report { at, size, value: self.samples });
        }
    }

    fn right_later(&mut self, samples: u64) {
        if samples != 0 {
            self.events.push_back(Event::Group(0, samples));
        }
    }

    /// Corrects the reports that the host knows about by now.
    pub fn correct(&mut self, host: &mut dyn Host) {
        while let Some(event) = self.events.front() {
            match *event {
                Event::Group(0, samples) => self.right += samples,
                Event::Group(group, samples) => match host.renderer().map(|r| r.is_seen(group)) {
                    Some(None) => return,
                    Some(Some(false)) => {}
                    Some(Some(true)) | None => self.right += samples,
                },
                Event::Reset => self.right = 0,
                Event::Report { at, size, value } => {
                    let mut now = [0; 8];
                    // The program may use the place for something else already.
                    let is_same = host.read(at, &mut now[..size]) && now[..size] == value.to_le_bytes()[..size];
                    if is_same && self.right != value {
                        host.write(at, &self.right.to_le_bytes()[..size]);
                    }
                }
            }
            self.events.pop_front();
        }
    }

    /// The semaphore of the 3D and compute engines, which can also report these.
    pub fn report(&mut self, r: &Registers, host: &mut dyn Host, value: u32) {
        let at = address(r, 0x6c0);
        let short = value >> 28 & 1 != 0;
        let count = match value >> 23 & 0x1f {
            1 | 5 => self.vertices,
            kind if is_samples(kind) => self.samples,
            3 | 0x12 => self.primitives,
            _ => 0,
        };
        match value & 3 {
            COUNTER => {
                release(host, at, count, short);
                if is_samples(value >> 23 & 0x1f) {
                    self.report_samples(host, at, if short { 4 } else { 8 });
                }
            }
            _ => {}
        }
    }
}

/// Whether what comes now is to be drawn at all.
pub fn is_wanted(r: &Registers, host: &dyn Host) -> bool {
    const NEVER: u32 = 0;
    const NOT_ZERO: u32 = 2;
    const EQUAL: u32 = 3;
    const DIFFERENT: u32 = 4;
    const NEXT: u64 = 16;
    let at = address(r, CONDITION);
    let count = |at: u64| {
        let mut bytes = [0; 8];
        host.read(at, &mut bytes).then_some(u64::from_le_bytes(bytes))
    };
    match r[CONDITION + 2] {
        // Before anything was set, it is not a condition.
        NEVER => at == 0,
        NOT_ZERO => count(at) != Some(0),
        kind @ (EQUAL | DIFFERENT) => match (count(at), count(at + NEXT)) {
            (Some(x), Some(y)) => (x == y) == (kind == EQUAL),
            _ => true,
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memory(Vec<u8>);

    impl Host for Memory {
        fn read(&self, at: u64, out: &mut [u8]) -> bool {
            let from = self.0.get(at as usize..at as usize + out.len());
            from.map(|from| out.copy_from_slice(from)).is_some()
        }

        fn write(&mut self, at: u64, data: &[u8]) -> bool {
            self.0[at as usize..at as usize + data.len()].copy_from_slice(data);
            true
        }

        fn increment_syncpoint(&mut self, _: u32) {}

        fn time(&self) -> u64 {
            7
        }
    }

    #[test]
    fn counts_decide_about_draws() {
        const SAMPLES: u32 = 2 << 23 | 2;
        let (mut memory, mut r) = (Memory(vec![0; 0x100]), vec![0; crate::METHODS]);
        let mut counters = Counters::default();
        assert!(is_wanted(&r, &memory));
        (r[AREA], r[AREA + 1], r[TOPOLOGY]) = (4 << 16, 3 << 16, 4);
        // Nothing was drawn between the first two reports, and something before the third one.
        for (i, draws) in [0, 0, 1].into_iter().enumerate() {
            (0..draws).for_each(|_| counters.add(&r, 6));
            r[0x6c1] = 0x20 + i as u32 * 16;
            counters.report(&r, &mut memory, SAMPLES);
        }
        assert_eq!(memory.0[0x40..0x50], [12, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
        let mut wanted = |at: u32, kind: u32| {
            (r[CONDITION + 1], r[CONDITION + 2]) = (at, kind);
            is_wanted(&r, &memory)
        };
        assert!(wanted(0x20, 3) && !wanted(0x20, 4) && !wanted(0x30, 3) && wanted(0x30, 4));
        assert!(!wanted(0x20, 2) && wanted(0x40, 2) && !wanted(0x20, 0) && wanted(0x20, 1));
        assert_eq!((counters.primitives, counters.vertices), (2, 6));
        counters.reset(&mut memory, 1);
        assert_eq!(counters.samples, 0);
    }

    #[test]
    fn the_long_count_of_samples_is_not_zero_when_something_was_drawn() {
        const LONG_SAMPLES: u32 = 0x0a80_f002;
        let (mut memory, mut r) = (Memory(vec![0; 0x100]), vec![0; crate::METHODS]);
        let mut counters = Counters::default();
        (r[AREA], r[AREA + 1], r[TOPOLOGY], r[0x6c1]) = (4 << 16, 3 << 16, 4, 0x20);
        assert_eq!(signal(&r, LONG_SAMPLES), None);
        counters.add(&r, 6);
        counters.report(&r, &mut memory, LONG_SAMPLES);
        assert_eq!(memory.0[0x20..0x30], [12, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
    }
}
