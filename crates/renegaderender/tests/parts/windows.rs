// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/windows.rs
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

//! Jobs whose storage buffers only have a part in common.

use super::jobs::{launch_at, machine, start, BUFFER, EXIT};
use super::*;

/// Each job adds to 64 words, which start somewhere else every time.
#[test]
fn jobs_with_moving_buffers_add_up() {
    let Some(mut m) = machine() else { return };
    let mut code = start();
    // Its own word, plus its own number and 1.
    code.extend([
        0xeed4_2000_0007_0000 | 2 << 8 | 9,
        0x5c10 << 48 | 8 << 20 | 7 << 16 | 9 << 8 | 9,
        0x3810 << 48 | 1 << 20 | 7 << 16 | 9 << 8 | 9,
        0xeedc_2000_0007_0000 | 2 << 8 | 9,
        EXIT,
    ]);
    let mut wanted: Vec<u32> = (0..160).map(|i| i * 1000).collect();
    m.write(BUFFER, &wanted.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
    let mut channel = Channel::default();
    for round in 0..3 {
        let places = [0, 32, 0, 32, 64, 8, 96, 0, 32];
        for (i, first) in places.into_iter().enumerate() {
            let is_last = i + 1 == places.len();
            launch_at(&mut channel, &mut m, BUFFER + first * 4, &code, [16, 1, 1], &[], is_last);
            (0..64).for_each(|i| wanted[first as usize + i] += i as u32 + 1);
        }
        channel.complete(&mut m);
        let bytes = &m.memory[BUFFER as usize..][..640];
        let now: Vec<u32> = bytes.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        assert_eq!(now, wanted, "round {round}");
        // The program changes a word that only some of them have.
        wanted[70] = 7;
        m.write(BUFFER + 280, &7u32.to_le_bytes());
    }
}
