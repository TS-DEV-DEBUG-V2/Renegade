// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/standstill.rs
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

//! Notices when a program no longer draws, and writes down what it waits for.

use std::time::{Duration, Instant};

use renegadekernel::Process;

/// Longer than any loading screen that stands still for a good reason, or nearly so.
const LONG: Duration = Duration::from_secs(6);

/// Tells it once for each time that a program stops.
#[derive(Default)]
pub struct Standstill {
    is_told: bool,
}

impl Standstill {
    /// `last` is when the last picture came. Has to be called now and then.
    pub fn look(&mut self, p: &Process, last: Instant, now: Instant) {
        if !self.is_news(now - last) {
            return;
        }
        renegadelog::warn!(Speed, "There was no new picture for {} s. The threads of the program:", LONG.as_secs());
        for line in p.standstill() {
            renegadelog::info!(Kernel, "{line}");
        }
    }

    fn is_news(&mut self, time: Duration) -> bool {
        let is_long = time >= LONG;
        is_long && !std::mem::replace(&mut self.is_told, is_long) || {
            self.is_told &= is_long;
            false
        }
    }
}

#[test]
fn a_standstill_is_told_once() {
    let mut standstill = Standstill::default();
    let seconds = [1, 6, 7, 0, 5, 9, 10];
    assert_eq!(seconds.map(|s| standstill.is_news(Duration::from_secs(s))), [false, true, false, false, false, true, false]);
}
