// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/exchanged.rs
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

//! Games put other memory at a GPU address that had something else before, for example for the next scene. What was
//! there may have been written long ago, so nobody writes anything that a watch could notice.

use std::sync::Arc;

use renegadecpu::mem::{Memory, Perm};

use super::gpu::with_bus;
use super::nv::Space;

#[test]
fn other_memory_at_the_same_place_is_a_change() {
    const AT: u64 = 0x4_0000_0000;
    const SIZE: u64 = 0x1_0000;
    let memory = Memory::new();
    let [one, two] = [0x10_0000u64, 0x20_0000];
    for (at, value) in [(one, 1u8), (two, 2)] {
        memory.map(at, SIZE, Perm::RW, 0).unwrap();
        memory.write_behind(at, &[value; 64]).unwrap();
    }
    let [before, after] = [one, two].map(|memory| Arc::new(Space::with(&[(AT, SIZE, memory)])));
    let watch = with_bus(&memory, &before, |host| {
        let watch = host.watch(AT, 64);
        assert!(watch.is_some() && host.unchanged(AT, 64, watch));
        watch
    });
    with_bus(&memory, &after, |host| assert!(!host.unchanged(AT, 64, watch)));
    // Nothing happened to what was there.
    with_bus(&memory, &before, |host| assert!(host.unchanged(AT, 64, watch)));
    memory.write_behind(one, &[3]).unwrap();
    with_bus(&memory, &before, |host| assert!(!host.unchanged(AT, 64, watch)));
}
