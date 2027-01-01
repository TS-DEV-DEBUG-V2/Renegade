// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/idle.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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

//! Waiting when no thread has anything to do.

use std::cell::Cell;
use std::time::{Duration, Instant};

use crate::alarm::Alarm;

/// Windows wakes sleeping threads at ticks, which are this far apart when a program asks for its best timer.
const TICK: Duration = Duration::from_micros(500);
/// Longer sleeps can miss a tick or two, so they end early and the rest is waited for on its own.
const NEAR: Duration = Duration::from_micros(1200);
/// Nobody notices this.
const FINE: Duration = Duration::from_micros(60);

/// Waits until `end`. An `exact` wait is hardly ever late, though programs sleep for one millisecond at a time, often many
/// times in a frame, and the host would add a half to each. It only looks at the clock all the time if no tick fits.
/// Ends early if the alarm rings.
pub fn wait_until(end: Instant, exact: bool, alarm: &Alarm) {
    // The clock goes on between two looks, so nothing may count on both.
    let left = || end.saturating_duration_since(Instant::now());
    if !exact {
        alarm.sleep(Some(left()));
        return;
    }
    if cfg!(windows) {
        if left() > NEAR + TICK {
            tick_after(left().saturating_sub(NEAR), alarm);
        }
        let to_tick = LAST_TICK.get().and_then(|last| {
            // The last tick that is not too late, if it is still to come.
            let ticks = (end + FINE).checked_duration_since(last)?.as_micros() / TICK.as_micros();
            (last + TICK * ticks as u32).checked_duration_since(Instant::now())
        });
        match to_tick {
            // Asking for a time between two ticks gets the later one.
            Some(time) if time > TICK / 2 => tick_after(time - TICK / 2, alarm),
            None if left() > TICK + TICK / 2 => tick_after(left().saturating_sub(TICK + TICK / 4), alarm),
            _ => {}
        }
    } else if let Some(sleep) = left().checked_sub(Duration::from_micros(100)) {
        alarm.sleep(Some(sleep));
    }
    while !alarm.is_rung() && Instant::now() < end {
        // Reading the clock costs more than waiting a little.
        for _ in 0..16 {
            std::hint::spin_loop();
        }
    }
}

thread_local! {
    static LAST_TICK: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn tick_after(sleep: Duration, alarm: &Alarm) {
    if !alarm.sleep(Some(sleep)) {
        LAST_TICK.set(Some(Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_waits_are_not_late() {
        // The host may take the processor away at any time, so what is usual counts. Other tests that run at the same time
        // can keep all processors busy for some seconds, and then it is measured again.
        let alarm = Alarm::new();
        let start = Instant::now();
        loop {
            let mut late: Vec<_> = (0..60)
                .map(|_| {
                    let end = Instant::now() + Duration::from_millis(1);
                    wait_until(end, true, &alarm);
                    Instant::now().checked_duration_since(end).expect("it waited long enough")
                })
                .collect();
            late.sort();
            if late[30] < Duration::from_micros(200) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "{:?}", late[30]);
        }
    }
}
