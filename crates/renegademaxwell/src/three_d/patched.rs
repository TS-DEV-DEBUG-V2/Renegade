// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/patched.rs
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

//! What a program writes into results that are still on their way back to it. Games start a particle like this: a few
//! bytes in a buffer that shaders move on in every picture. Only those bytes go to the renderer, in order with the draws
//! and jobs, and nobody waits.

use super::*;
use crate::render::{Patch, Shared};

/// Bytes that the program wrote after the results were asked for, which are older than these.
pub(super) struct Newer {
    place: u64,
    from: usize,
    data: Vec<u8>,
}

/// Puts what is newer over results.
pub(super) fn put_over(newer: &[Newer], place: u64, results: &mut [u8]) {
    for n in newer.iter().filter(|n| n.place == place) {
        if let Some(part) = results.get_mut(n.from..n.from + n.data.len()) {
            part.copy_from_slice(&n.data);
        }
    }
}

impl ThreeD {
    /// What the program changed in a buffer that only the renderer has all of. `None` if that cannot be told.
    pub(super) fn patch(&mut self, host: &dyn Host, at: u64, place: u64, size: u32) -> Option<Patch> {
        let storage = &mut self.storage;
        let is_alone = storage.touching(place, place + size as u64).iter().all(|&(from, (length, _))| (from, length) == (place, size));
        if !is_alone || storage.later.writes(at, size as u64) {
            return None;
        }
        let copy = storage.copies.get_mut(&place).filter(|c| c.len() == size as usize)?;
        let mut now = vec![0; size as usize];
        if !host.read(at, &mut now) {
            return None;
        }
        let mut patch = Patch::default();
        for (start, end) in merge::changes(Some(&copy[..]), &now) {
            let data = &now[start..end];
            patch.parts.push(Shared { place, from: patch.data.len() as u32, to: start as u32, size: data.len() as u32 });
            patch.data.extend_from_slice(data);
            copy[start..end].copy_from_slice(data);
            storage.later.newer(place, || Newer { place, from: start, data: data.to_vec() });
        }
        renegadelog::count!("patched results", patch.data.len());
        Some(patch)
    }
}

#[test]
fn newer_bytes_stay() {
    let newer = [Newer { place: 1, from: 2, data: vec![7, 7] }, Newer { place: 2, from: 0, data: vec![9] }];
    let mut results = [0; 5];
    put_over(&newer, 1, &mut results);
    assert_eq!(results, [0, 0, 7, 7, 0]);
}
