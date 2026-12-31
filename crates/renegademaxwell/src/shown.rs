// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shown.rs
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

//! Which part of a finished picture gets on the screen. Programs that draw with fewer pixels than their screen has often fill
//! only the upper left part of it, and tell the system to show just that. Only what is laid over pictures has to know.

use std::sync::atomic::{AtomicU64, Ordering};

/// Left, top, width and height with 16 bits each, or 0 for all of it.
static PART: AtomicU64 = AtomicU64::new(0);

fn pack(part: [u32; 4]) -> u64 {
    part.iter().rev().fold(0, |all, &v| all << 16 | v.min(0xffff) as u64)
}

fn unpack(part: u64) -> Option<[u32; 4]> {
    (part != 0).then(|| std::array::from_fn(|i| (part >> (16 * i)) as u32 & 0xffff))
}

/// The part of the picture that is going to be asked for next.
pub fn set(part: [u32; 4]) {
    PART.store(pack(part), Ordering::Relaxed);
}

/// That part, or all of a picture of this size.
pub fn part_of(size: [u32; 2]) -> [u32; 4] {
    let fits = |p: &[u32; 4]| p[2] != 0 && p[3] != 0 && p[0] + p[2] <= size[0] && p[1] + p[3] <= size[1];
    unpack(PART.load(Ordering::Relaxed)).filter(fits).unwrap_or([0, 0, size[0], size[1]])
}

#[test]
fn parts_fit_their_picture() {
    assert_eq!(part_of([1600, 900]), [0, 0, 1600, 900]);
    set([16, 8, 1280, 720]);
    assert_eq!(part_of([1600, 900]), [16, 8, 1280, 720]);
    assert_eq!(part_of([1280, 720]), [0, 0, 1280, 720], "of another picture");
    set([0; 4]);
    assert_eq!(part_of([1600, 900]), [0, 0, 1600, 900]);
}
