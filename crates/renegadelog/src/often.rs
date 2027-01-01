// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadelog/src/counts.rs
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

//! Counts how often things happen in a second, for finding out why something is slow. Does nothing unless `RENEGADE_COUNTS` is
//! set when the program starts.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, Once, PoisonError};
use std::time::Duration;

static IS_ON: AtomicBool = AtomicBool::new(false);
static ALL: Mutex<Vec<&'static Count>> = Mutex::new(Vec::new());

/// How often one thing happened, and how much of it there was.
pub struct Count {
    name: &'static str,
    times: AtomicU64,
    sum: AtomicU64,
    known: Once,
}

impl Count {
    pub const fn new(name: &'static str) -> Count {
        Count { name, times: AtomicU64::new(0), sum: AtomicU64::new(0), known: Once::new() }
    }

    #[cold]
    pub fn add(&'static self, sum: u64) {
        self.known.call_once(|| ALL.lock().unwrap_or_else(PoisonError::into_inner).push(self));
        self.times.fetch_add(1, Ordering::Relaxed);
        self.sum.fetch_add(sum, Ordering::Relaxed);
    }

    /// The numbers since the last time, if it happened at all.
    fn take(&self) -> Option<String> {
        let (times, sum) = (self.times.swap(0, Ordering::Relaxed), self.sum.swap(0, Ordering::Relaxed));
        (times != 0).then(|| format!("{} {times} ({sum})", self.name))
    }
}

#[inline(always)]
pub fn is_on() -> bool {
    IS_ON.load(Ordering::Relaxed)
}

/// Starts telling every second, if somebody wants to know.
pub fn start() {
    if std::env::var_os("RENEGADE_COUNTS").is_none() || IS_ON.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut all: Vec<String> = ALL.lock().unwrap_or_else(PoisonError::into_inner).iter().filter_map(|c| c.take()).collect();
        all.sort();
        crate::info!(Speed, "In this second: {}", all.join(", "));
        let waits = crate::waits::take();
        if !waits.is_empty() {
            crate::info!(Speed, "Waited: {}", waits.join("; "));
        }
        crate::info!(Speed, "Million cycles: {:?}", crate::busy::take());
    });
}

/// Counts that something happened, with how much if that is given.
#[macro_export]
macro_rules! count {
    ($name:literal) => {
        $crate::count!($name, 0)
    };
    ($name:literal, $sum:expr) => {
        if $crate::often::is_on() {
            static COUNT: $crate::often::Count = $crate::often::Count::new($name);
            COUNT.add($sum as u64);
        }
    };
}

#[test]
fn counts_start_anew() {
    static COUNT: Count = Count::new("tests");
    assert_eq!(COUNT.take(), None);
    COUNT.add(3);
    COUNT.add(4);
    assert_eq!((COUNT.take(), COUNT.take()), (Some("tests 2 (7)".into()), None));
}
