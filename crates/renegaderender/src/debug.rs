// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/debug.rs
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

//! What can be shown on top of pictures to see how a program draws them.

use std::sync::atomic::{AtomicU8, Ordering};

static VIEW: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum View {
    #[default]
    Off,
    /// The boxes with which programs ask what can be seen, before they draw what is inside.
    Boxes,
    /// The edges of all triangles.
    Wires,
    /// How often each pixel is drawn.
    Overdraw,
    /// Every draw has a color of its own.
    Draws,
}

impl View {
    pub const ALL: [View; 5] = [View::Off, View::Boxes, View::Wires, View::Overdraw, View::Draws];
}

/// Counts from the next picture on.
pub fn set_view(view: View) {
    VIEW.store(view as u8, Ordering::Relaxed);
}

pub(crate) fn view() -> View {
    View::ALL.get(VIEW.load(Ordering::Relaxed) as usize).copied().unwrap_or_default()
}

#[test]
fn every_view_has_its_number() {
    assert!(View::ALL.iter().enumerate().all(|(i, v)| *v as usize == i));
}
