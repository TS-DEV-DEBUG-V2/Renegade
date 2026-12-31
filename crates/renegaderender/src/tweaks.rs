// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/tweaks.rs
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

//! Choices for how pictures are drawn that go against what programs ask for. They count at once.

use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};

/// 0 leaves it to the program.
static ANISOTROPY: AtomicU32 = AtomicU32::new(0);
static NEW_SHADERS: AtomicU8 = AtomicU8::new(NewShaders::Smart as u8);

/// What happens to things whose shaders are still being compiled.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NewShaders {
    /// The game waits for all of them.
    Wait,
    /// Things that are drawn again soon anyway are left out until then, and the game waits for the others.
    #[default]
    Smart,
    /// Everything is left out until then, even what is only drawn once.
    Skip,
}

/// How many samples textures get at most where they are seen at an angle, or 0 for what the program wants.
pub fn set_anisotropy(samples: u32) {
    ANISOTROPY.store(samples.min(16), Ordering::Relaxed);
}

pub fn set_new_shaders(what: NewShaders) {
    NEW_SHADERS.store(what as u8, Ordering::Relaxed);
}

pub(crate) fn new_shaders() -> NewShaders {
    let all = [NewShaders::Wait, NewShaders::Smart, NewShaders::Skip];
    all[NEW_SHADERS.load(Ordering::Relaxed) as usize % all.len()]
}

/// What a sampler gets that asks for this. Only those that are smooth in every way can have more.
pub(crate) fn anisotropy(asked: u32, is_smooth: bool) -> u32 {
    match ANISOTROPY.load(Ordering::Relaxed) {
        _ if !is_smooth => 1,
        0 => asked.max(1),
        wanted => wanted,
    }
}

#[test]
fn only_smooth_textures_get_more() {
    assert_eq!((anisotropy(4, true), anisotropy(0, true), anisotropy(4, false)), (4, 1, 1));
    set_anisotropy(16);
    assert_eq!((anisotropy(4, true), anisotropy(4, false)), (16, 1));
    set_anisotropy(0);
}
