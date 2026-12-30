// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/later.rs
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

//! Results that are still on their way back from the host. A program that asks to be told when work is done may look at
//! them then, so it is told once they are in its memory. Until that happens the GPU goes on with other work.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError};

use super::ranges::Ranges;
use super::*;

/// Something to tell the program.
enum Signal {
    Write(u64, Vec<u8>),
    Increment(u32),
}

/// Results that were asked for together, and what is said once they are there.
struct Round {
    /// Buffers that shaders wrote to.
    places: Ranges,
    answer: Receiver<Vec<Option<Vec<u8>>>>,
    signals: Vec<Signal>,
    /// Everything that the signals write is between these addresses.
    written: (u64, u64),
}

/// What has to happen in this order.
#[derive(Default)]
pub(super) struct Later {
    rounds: VecDeque<Round>,
}

impl Later {
    pub fn is_empty(&self) -> bool {
        self.rounds.is_empty()
    }

    /// Whether the renderer has this buffer, and memory does not yet.
    pub fn has(&self, place: u64, size: u32) -> bool {
        self.rounds.iter().any(|r| r.places.has(place, size))
    }

    /// The buffer that all of a range is in, with its size.
    pub fn holding(&self, place: u64, size: u64) -> Option<(u64, u32)> {
        self.rounds.iter().find_map(|r| r.places.holding(place, size))
    }

    /// Whether a buffer has something in part of guest memory, from start to end.
    pub fn touches(&self, from: u64, to: u64) -> bool {
        self.rounds.iter().any(|r| r.places.touching(from, to).next().is_some())
    }

    /// Whether something is going to be written to a range, by GPU address and size.
    pub fn writes(&self, at: u64, size: u64) -> bool {
        let end = at + size;
        let is_there = |s: &Signal| matches!(s, Signal::Write(to, data) if *to < end && at < to + data.len() as u64);
        self.rounds.iter().any(|r| r.written.0 < end && at < r.written.1 && r.signals.iter().any(is_there))
    }

    fn signal(&mut self, signal: Signal) {
        let Some(round) = self.rounds.back_mut() else { return };
        if let Signal::Write(at, data) = &signal {
            round.written = (round.written.0.min(*at), round.written.1.max(at + data.len() as u64));
        }
        round.signals.push(signal);
    }
}

/// Takes what would tell the program that work is done.
pub struct Held<'a> {
    host: &'a mut dyn Host,
    later: &'a mut Later,
}

impl Host for Held<'_> {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.host.read(at, out)
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        self.later.signal(Signal::Write(at, data.to_vec()));
        true
    }

    fn increment_syncpoint(&mut self, id: u32) {
        self.later.signal(Signal::Increment(id));
    }

    fn time(&self) -> u64 {
        self.host.time()
    }

    fn locate(&self, at: u64) -> Option<u64> {
        self.host.locate(at)
    }
}

impl ThreeD {
    pub fn is_waiting(&self) -> bool {
        !self.storage.later.is_empty()
    }

    /// A host whose signals wait for the results that are on their way.
    pub fn hold_signals<'a>(&'a mut self, host: &'a mut dyn Host) -> Held<'a> {
        Held { host, later: &mut self.storage.later }
    }

    /// Asks for everything that shaders wrote, without waiting for it if the renderer can do that.
    pub fn settle_later(&mut self, host: &mut dyn Host) {
        if !self.storage.has_new() {
            return;
        }
        let (places, changed) = self.storage.take_changes();
        let wanted: Vec<_> = changed.iter().map(|&(place, (size, _))| (place, size)).collect();
        match host.renderer().and_then(|r| r.storage_later(&wanted)) {
            Some(answer) => {
                let round = Round { places, answer, signals: Vec::new(), written: (u64::MAX, 0) };
                self.storage.later.rounds.push_back(round);
            }
            None => {
                self.deliver(host, true);
                self.bring_back(host, changed);
            }
        }
    }

    /// Does what has waited and can be done now, or with `all` everything.
    pub fn deliver(&mut self, host: &mut dyn Host, all: bool) {
        if all && self.is_waiting() {
            if let Some(renderer) = host.renderer() {
                renderer.hurry();
            }
        }
        while let Some(round) = self.storage.later.rounds.front() {
            let data = match round.answer.try_recv() {
                Err(TryRecvError::Empty) if !all => return,
                Err(TryRecvError::Empty) => round.answer.recv().unwrap_or_default(),
                data => data.unwrap_or_default(),
            };
            let Some(mut round) = self.storage.later.rounds.pop_front() else { return };
            self.put_back(host, round.places.take(), data);
            for signal in round.signals {
                match signal {
                    Signal::Write(at, data) => {
                        if !host.write(at, &data) {
                            renegadelog::warn!(Gpu, "The GPU released a semaphore at {at:#x}, which is not mapped");
                        }
                    }
                    Signal::Increment(id) => host.increment_syncpoint(id),
                }
            }
        }
    }
}
