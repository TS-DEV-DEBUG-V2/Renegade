// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/repeat.rs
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

//! Instances. The guest draws each one on its own, and they become one draw of the host as long as nothing else changes
//! in between.

use super::*;

/// The draw that may still get more instances.
pub(super) struct Repeating {
    /// One for each step of it, such as the layers of the target.
    draws: Vec<Draw>,
    /// The attributes that are new for each instance, and the number of the last instance.
    pub(super) attributes: Vec<u32>,
    instance: u32,
    /// Vertices or indices: the first one and how many.
    range: [u32; 2],
    indexed: bool,
    /// How many instances there can be.
    most: u32,
}

impl Repeating {
    const MOST: u32 = 1 << 16;

    /// Whether what the registers say now is the instance after this one.
    pub(super) fn goes_on(&self, r: &Registers, instance: u32, indexed: bool) -> bool {
        instance == self.instance && indexed == self.indexed && range(r, indexed) == self.range
    }

    /// How many more instances there can be.
    pub(super) fn room(&self) -> u32 {
        let most = self.draws.iter().map(|d| d.instances).max().unwrap_or(0);
        Repeating::MOST.min(self.most).saturating_sub(most)
    }

    /// Adds instances with what is new for each of them.
    pub(super) fn add(&mut self, rows: &[u8], times: u32) {
        for draw in &mut self.draws {
            draw.rows.extend_from_slice(rows);
            draw.instances += times;
        }
        self.instance = self.instance.wrapping_add(times);
    }
}

/// Where a draw starts and how long it is.
fn range(r: &Registers, indexed: bool) -> [u32; 2] {
    if indexed { [r[0x5f7], r[0x5f8]] } else { [r[0x35d], r[0x35e]] }
}

/// Whether a method can be part of another instance, so that it does not have to end the last draw.
pub fn repeats(r: &Registers, method: usize, value: u32) -> bool {
    match method {
        // Starts with the next instance of the same primitives.
        0x586 => value >> 26 & 1 != 0 && (value ^ r[0x586]) & 0xffff == 0,
        0x585 => true,
        0x35d | 0x35e | 0x5f7 | 0x5f8 => r[method] == value,
        _ => false,
    }
}

impl ThreeD {
    /// Keeps a draw until it is known how many instances there are.
    pub(super) fn hold(
        &mut self, r: &Registers, host: &mut dyn Host, draws: Vec<Draw>, attributes: Vec<u32>, indexed: bool, most: u32,
    ) {
        self.release(host);
        let range = range(r, indexed);
        self.repeating = Some(Repeating { draws, attributes, instance: self.instance, range, indexed, most });
    }

    /// Hands over the draw that waits, if there is one.
    pub fn release(&mut self, host: &mut dyn Host) {
        if let Some(waiting) = self.repeating.take() {
            if let Some(renderer) = host.renderer() {
                waiting.draws.into_iter().for_each(|draw| renderer.draw(draw));
            }
        }
    }

    pub fn is_holding(&self) -> bool {
        self.repeating.is_some()
    }

    /// Adds an instance to the draw that waits. `false` if that is not what this is.
    pub(super) fn repeat(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool) -> bool {
        let Some(last) = &mut self.repeating else { return false };
        let is_next = self.instance == last.instance.wrapping_add(1);
        let is_full = last.draws.iter().any(|d| d.instances >= Repeating::MOST.min(last.most));
        if !is_next || indexed != last.indexed || range(r, indexed) != last.range || is_full {
            return false;
        }
        if last.attributes.is_empty() {
            last.draws.iter_mut().for_each(|draw| draw.instances += 1);
            last.instance = self.instance;
            return true;
        }
        if self.storage.has_changes() {
            let attributes = last.attributes.clone();
            self.settle_streams(r, host, &attributes);
        }
        let Some(last) = &mut self.repeating else { return false };
        renegadelog::count!("instances one by one");
        let Ok(row) = rows::row(r, host, &last.attributes, [self.instance, r[0x50e]]) else { return false };
        for draw in &mut last.draws {
            draw.rows.extend_from_slice(&row);
            draw.instances += 1;
        }
        last.instance = self.instance;
        true
    }
}
