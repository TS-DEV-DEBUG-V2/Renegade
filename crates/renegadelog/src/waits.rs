// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadelog/src/waits.rs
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

//! Counts waits by the line of code that had to wait, next to what `often` counts. What costs time without costing cycles
//! can not be seen in any other way.

use std::collections::BTreeMap;
use std::panic::Location;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

type Place = (&'static str, &'static str, u32);

/// How often, for how many microseconds, and the longest.
static ALL: Mutex<BTreeMap<Place, (u32, u64, u64)>> = Mutex::new(BTreeMap::new());

/// Runs something that may wait for another thread or for the host's GPU.
#[track_caller]
pub fn wait<T>(what: &'static str, run: impl FnOnce() -> T) -> T {
    if !crate::often::is_on() {
        return run();
    }
    let (caller, start) = (Location::caller(), Instant::now());
    let result = run();
    let took = start.elapsed().as_micros() as u64;
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let (times, sum, longest) = all.entry((what, caller.file(), caller.line())).or_default();
    (*times, *sum, *longest) = (*times + 1, *sum + took, took.max(*longest));
    result
}

/// What there was since the last time, longest first.
pub(crate) fn take() -> Vec<String> {
    let all = std::mem::take(&mut *ALL.lock().unwrap_or_else(PoisonError::into_inner));
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(_, (_, sum, _))| std::cmp::Reverse(*sum));
    let name = |file: &str| file.rsplit(['/', '\\']).next().unwrap_or_default().to_string();
    all.into_iter()
        .map(|((what, file, line), (times, sum, longest))| format!("{what} at {}:{line} {times} times, {sum} us, longest {longest}", name(file)))
        .collect()
}

#[test]
fn nothing_is_noted_unless_asked_for() {
    assert_eq!(wait("a test", || 5), 5);
    assert!(take().is_empty());
}
