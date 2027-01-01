// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/spread.rs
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

//! Draws that the host has to do in several steps: one for each layer that they reach, and one for each size of target.

use super::*;

/// What a draw without targets is done on, which nobody ever sees.
const NOWHERE: u64 = 0xfffe_0000_0000_0000;

pub(super) fn nowhere([width, height]: [u32; 2]) -> Target {
    Target { at: NOWHERE, width, height, format: Format::R8 }
}

/// One of the steps.
#[derive(Clone)]
pub(super) struct Step {
    pub targets: Vec<Option<Target>>,
    pub size: [u32; 2],
    pub depth: Option<u64>,
    pub layer: u32,
}

/// How many layers the targets have, if a program chooses among them.
pub(super) fn layers(r: &Registers, order: &[usize]) -> u32 {
    const MOST: u32 = 64;
    let has_target = |&&i: &&usize| r[0x204 + i.min(7) * 0x10] != 0;
    let colors = order.iter().filter(has_target).map(|&i| r[0x206 + i.min(7) * 0x10] & 0xffff);
    colors.min().unwrap_or(r[0x48c] & 0xffff).clamp(1, MOST)
}

/// `sizes` are all sizes that the targets have.
pub(super) fn steps(
    r: &Registers,
    host: &dyn Host,
    order: &[usize],
    layers: u32,
    fallback: Option<[u32; 2]>,
) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    let mut numbers: Vec<u32> = (0..layers).collect();
    // What goes to the layer after the last one ends up in the first one. Tables of colors in volumes rely on it.
    let is_volume = |&i: &usize| r[0x205 + i.min(7) * 0x10] >> 16 & 1 != 0;
    if layers > 1 && order.iter().any(is_volume) {
        numbers.push(layers);
    }
    for layer in numbers {
        let place = layer % layers;
        let targets = order.iter().map(|&i| target(r, host, i, place)).collect::<Result<Vec<_>, _>>()?;
        let buffer = depth_buffer(r, host, place);
        let mut sizes: Vec<[u32; 2]> = Vec::new();
        for size in targets.iter().flatten().map(|t| [t.width, t.height]) {
            if !sizes.contains(&size) {
                sizes.push(size);
            }
        }
        let depth = buffer.map(|b| b.0);
        if sizes.is_empty() {
            let Some(size) = buffer.map(|(_, size)| size).or(fallback) else {
                // Nobody would see it, and it changes nothing.
                return Ok(Vec::new());
            };
            let targets = if buffer.is_none() { vec![Some(nowhere(size))] } else { targets };
            steps.push(Step { targets, size, depth, layer });
            continue;
        }
        for size in sizes {
            let targets = targets.iter().map(|t| t.filter(|t| [t.width, t.height] == size)).collect();
            steps.push(Step { targets, size, depth, layer });
        }
    }
    Ok(steps)
}
