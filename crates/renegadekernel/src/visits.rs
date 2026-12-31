// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/visits.rs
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

//! Looking after a program while it runs: whoever started it can exchange input and pictures with it every few milliseconds,
//! without all cores having to stop for that. Some of them may be reading a large file, and sound would have to wait.

use std::time::{Duration, Instant};

use crate::{End, Process};

/// Says whether the program goes on.
type Visitor<'a> = dyn FnMut(&mut Process) -> bool + 'a;

pub(crate) struct Visits {
    visitor: *mut Visitor<'static>,
    every: Duration,
    pub next: Instant,
}

// SAFETY: only the thread that called `run_visited` uses the pointer.
unsafe impl Send for Visits {}

impl Process {
    /// Runs until the process ends or `visitor` returns false. It is called about as often as `every` says, on this thread.
    pub fn run_visited(&mut self, every: Duration, visitor: &mut Visitor) -> End {
        /// Workers have to agree on some time.
        const ROUND: Duration = Duration::from_secs(3600);
        if self.end.is_none() {
            let visitor: *mut Visitor = visitor;
            // SAFETY: this only changes how long it may be used, and it is forgotten below.
            let visitor = unsafe { std::mem::transmute::<*mut Visitor<'_>, *mut Visitor<'static>>(visitor) };
            self.visits = Some(Visits { visitor, every, next: Instant::now() + every });
            self.work_until(Instant::now() + ROUND);
            self.visits = None;
        }
        self.end.clone().unwrap_or(End::TimedOut)
    }

    /// Only for the first worker, which is the thread that called `run_visited`.
    pub(crate) fn visit(&mut self, now: Instant) {
        let Some(mut visits) = self.visits.take_if(|v| v.next <= now) else { return };
        self.cheat(now);
        // SAFETY: `run_visited` waits for this, and nobody else can take it now.
        self.recess |= !unsafe { (*visits.visitor)(self) };
        visits.next = now + visits.every;
        self.visits = Some(visits);
    }
}
