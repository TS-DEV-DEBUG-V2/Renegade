// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/begun.rs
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

//! What is on a surface before anything is drawn there. For the program it is only memory, so a picture that it loaded can
//! be the start of one that is drawn, such as a sheet of tiles of which only some move. When the program loads another
//! picture to the same place, that counts from then on.

use rustc_hash::FxHashMap;

use super::*;

/// Where the pixels of a target are.
struct Source {
    at: u64,
    /// `None` if lines follow each other.
    layout: Option<Layout>,
    pitch: usize,
    row: usize,
    rows: usize,
}

impl Source {
    /// `None` for what is not the same in memory as at the host.
    fn of(r: &Registers, index: usize, layer: u32, target: &Target) -> Option<Source> {
        let r = &r[0x200 + index.min(7) * 0x10..];
        let (is_volume, is_linear) = (r[5] >> 16 & 1 != 0, r[5] >> 12 & 1 != 0);
        if is_volume || matches!(r[4], 0xe8 | 0xe9 | 0xf8) {
            return None;
        }
        let (row, rows) = ((target.width * target.format.bytes()) as usize, target.height as usize);
        let layout = if is_linear { None } else { Some(Layout::new(row, rows, 1, r[5] >> 4 & 7, 0)?) };
        let at = address(r, 0) + (r[8] as u64 + layer as u64) * (r[7] as u64 * 4);
        Some(Source { at, layout, pitch: r[2] as usize, row, rows })
    }

    fn size(&self) -> usize {
        self.layout.as_ref().map_or(self.pitch * (self.rows - 1) + self.row, Layout::size)
    }

    /// Pixels in lines.
    fn unpack(&self, data: &[u8]) -> Vec<u8> {
        let mut pixels = vec![0; self.row * self.rows];
        for (y, line) in pixels.chunks_exact_mut(self.row).enumerate() {
            match &self.layout {
                Some(layout) => layout.read_line(data, 0, 0, y, 0, line),
                None => line.copy_from_slice(&data[y * self.pitch..][..self.row]),
            }
        }
        pixels
    }
}

/// A surface that began with what was in memory.
struct Start {
    size: usize,
    watch: Watch,
    print: u64,
    /// The list of commands when it was right, and the writes of the GPU until then.
    right: (u64, u64),
    /// How often something else in the same pages was written.
    for_nothing: u32,
}

#[derive(Default)]
pub(super) struct Begun(FxHashMap<u64, Start>);

impl ThreeD {
    /// The target is about to be drawn on, and not all of it is cleared before.
    pub(super) fn start(&mut self, r: &Registers, host: &mut dyn Host, index: usize, layer: u32, target: Target) {
        /// Then it is not worth it to look any more.
        const MOST: u32 = 16;
        let Some(renderer) = host.renderer() else { return };
        let is_there = renderer.surface(target.at).is_some();
        if is_there && !self.begun.0.contains_key(&target.at) {
            return;
        }
        let Some(source) = Source::of(r, index, layer, &target) else { return };
        let (at, size) = (source.at, source.size());
        let right = (self.list, host.writes());
        let before = self.begun.0.get_mut(&target.at).filter(|b| is_there && b.size == size);
        let known = match before {
            Some(known) => {
                let (list, writes) = std::mem::replace(&mut known.right, right);
                if list == self.list && host.unwritten(at, size, writes) || host.unchanged(at, size, Some(known.watch)) {
                    return;
                }
                Some((known.print, known.for_nothing + 1))
            }
            None => None,
        };
        self.begun.0.remove(&target.at);
        if known.is_some_and(|k| k.1 > MOST) || is_there && known.is_none() {
            return;
        }
        self.settle_for(host, [(at, size as u64)]);
        // Before reading, so that nothing gets lost in between.
        let watch = host.watch(at, size);
        let mut data = Buffer::new(size);
        if !host.read(at, &mut data) {
            return;
        }
        let print = crate::fingerprint::of(&data);
        let is_same = known.is_some_and(|k| k.0 == print);
        if let Some(watch) = watch {
            let for_nothing = known.filter(|_| is_same).map_or(0, |k| k.1);
            self.begun.0.insert(target.at, Start { size, watch, print, right, for_nothing });
        }
        // New surfaces are empty anyway.
        if is_same || !is_there && data.iter().all(|&b| b == 0) {
            return;
        }
        let pixels = source.unpack(&data);
        if let Some(renderer) = host.renderer() {
            renderer.start(target, pixels);
        }
    }

    /// All of it is cleared, and what was in memory does not matter any more.
    pub(super) fn start_empty(&mut self, target: Target) {
        self.begun.0.remove(&target.at);
    }
}
