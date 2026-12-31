// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/progress.rs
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

//! How far the building of pipelines is, for showing it while a game runs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

static WANTED: AtomicUsize = AtomicUsize::new(0);
static BUILT: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<(Instant, f32)>> = Mutex::new(None);

/// What is known about the pipelines of the game that runs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Building {
    pub ready: usize,
    /// Asked for, but not ready.
    pub waiting: usize,
    /// When the last one was ready, and how many milliseconds it took.
    pub last: Option<(Instant, f32)>,
}

pub fn building() -> Building {
    let ready = BUILT.load(Ordering::Relaxed);
    let last = *LAST.lock().unwrap_or_else(PoisonError::into_inner);
    Building { ready, waiting: WANTED.load(Ordering::Relaxed).saturating_sub(ready), last }
}

/// Another game starts.
pub(super) fn begin() {
    WANTED.store(0, Ordering::Relaxed);
    BUILT.store(0, Ordering::Relaxed);
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

pub(super) fn wanted() {
    WANTED.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn built(milliseconds: f32) {
    BUILT.fetch_add(1, Ordering::Relaxed);
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), milliseconds));
}
