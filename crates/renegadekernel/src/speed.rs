// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/speed.rs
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

//! How fast time goes for programs, for skipping what takes long. The clock that they see and the screen's refreshes go
//! together, so that both kinds of programs follow it.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::start;

/// In percent.
const USUAL: u32 = 100;
const MOST: u32 = 1000;

static PERCENT: AtomicU32 = AtomicU32::new(USUAL);
/// What to add to the host's time since `SINCE`, which goes at another speed, in nanoseconds.
static SINCE: AtomicU64 = AtomicU64::new(0);
static BASE: AtomicU64 = AtomicU64::new(0);
/// Goes up before and after each change, so that nobody takes half of one.
static CHANGES: AtomicU64 = AtomicU64::new(0);
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn host() -> u64 {
    start().elapsed().as_nanos() as u64
}

fn from(host: u64, since: u64, base: u64, percent: u32) -> u64 {
    let passed = host.saturating_sub(since);
    base + if percent == USUAL { passed } else { (passed as u128 * percent as u128 / USUAL as u128) as u64 }
}

/// The time that programs see, in nanoseconds.
pub(crate) fn time() -> u64 {
    loop {
        let before = CHANGES.load(Ordering::Acquire);
        // Taken later, it could be from before the change.
        let now = host();
        let time = from(now, SINCE.load(Ordering::Acquire), BASE.load(Ordering::Acquire), PERCENT.load(Ordering::Acquire));
        if before % 2 == 0 && CHANGES.load(Ordering::Acquire) == before {
            return time;
        }
        std::hint::spin_loop();
    }
}

fn change(base: Option<u64>, percent: Option<u32>) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let (now, old) = (host(), PERCENT.load(Ordering::Relaxed));
    let time = from(now, SINCE.load(Ordering::Relaxed), BASE.load(Ordering::Relaxed), old);
    CHANGES.fetch_add(1, Ordering::AcqRel);
    SINCE.store(now, Ordering::Release);
    BASE.store(base.unwrap_or(time), Ordering::Release);
    PERCENT.store(percent.unwrap_or(old), Ordering::Release);
    CHANGES.fetch_add(1, Ordering::AcqRel);
}

/// Puts the clock back to an earlier time, from where it goes on.
pub(crate) fn set_time(time: u64) {
    change(Some(time), None);
}

/// Lets time go faster, or slower, for all programs. It is 100 % usually.
pub fn set_speed(percent: u32) {
    let percent = percent.clamp(10, MOST);
    if PERCENT.load(Ordering::Relaxed) != percent {
        change(None, Some(percent));
    }
}

/// How long the host has to wait for something that takes this long for programs.
pub(crate) fn on_host(time: Duration) -> Duration {
    match PERCENT.load(Ordering::Relaxed) {
        USUAL => time,
        percent => time * USUAL / percent,
    }
}

#[test]
fn faster_time_goes_on_from_where_it_was() {
    assert_eq!(from(1_000, 400, 50, 100), 650);
    assert_eq!(from(1_000, 400, 50, 300), 1_850);
    // Before anything changes the speed again, no other test may look at it.
    let before = time();
    set_speed(400);
    let start = std::time::Instant::now();
    std::thread::sleep(Duration::from_millis(20));
    let (passed, real) = (time() - before, start.elapsed().as_nanos() as u64);
    set_speed(100);
    assert!(passed >= real * 4 - 1_000_000, "{passed} {real}");
    assert_eq!(on_host(Duration::from_millis(16)), Duration::from_millis(16));
}
