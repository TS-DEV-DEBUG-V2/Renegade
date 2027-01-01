// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/surfaces.rs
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

//! The targets of the last draw. Most draws go to the same ones as the one before, and then they do not have to be looked up
//! and sorted by size again.

use super::spread::Step;
use super::*;

/// Registers of all colors, and of the depth buffer.
const COLORS: std::ops::Range<usize> = 0x200..0x280;
const DEPTH: [usize; 9] = [0x3f8, 0x3f9, 0x3fa, 0x3fb, 0x3fc, 0x48a, 0x48b, 0x54e, 0x5e7];

#[derive(Default)]
pub(super) struct Surfaces {
    /// The list of commands that it was in, as addresses can mean something else after it.
    list: u64,
    colors: Vec<u32>,
    depth: [u32; DEPTH.len()],
    others: (Vec<usize>, u32, Option<[u32; 2]>),
    steps: Vec<Step>,
}

impl ThreeD {
    /// The same as `spread::steps`.
    pub(super) fn steps(
        &mut self, r: &Registers, host: &dyn Host, order: &[usize], layers: u32, fallback: Option<[u32; 2]>,
    ) -> Result<Vec<Step>, String> {
        let depth = DEPTH.map(|i| r[i]);
        let last = &mut self.surfaces;
        let is_same = last.list == self.list
            && last.depth == depth
            && (&last.others.0[..], last.others.1, last.others.2) == (order, layers, fallback)
            && last.colors == r[COLORS];
        if !is_same {
            // Nothing is known if this fails.
            last.colors.clear();
            last.steps = spread::steps(r, host, order, layers, fallback)?;
            (last.list, last.depth, last.others) = (self.list, depth, (order.to_vec(), layers, fallback));
            last.colors.extend_from_slice(&r[COLORS]);
        }
        Ok(last.steps.clone())
    }
}
