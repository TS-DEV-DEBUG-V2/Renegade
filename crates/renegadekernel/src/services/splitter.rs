// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/splitter.rs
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

//! Splitters of the audio renderer: they send one sound to several mixes, each with its own volumes.

use super::audio::{Bytes, MIX_BUFFERS};

/// One of the places a splitter sends to.
#[derive(Clone)]
pub struct Way {
    pub mix: u32,
    pub used: bool,
    pub gains: [f32; MIX_BUFFERS],
}

#[derive(Clone, Default)]
pub struct Splitters {
    /// The numbers of the ways of each splitter.
    all: Vec<Vec<u32>>,
    ways: Vec<Way>,
}

impl Splitters {
    /// Takes the splitters and ways that changed. They are marked, so that new fields at their ends do not matter.
    pub fn update(&mut self, v: Bytes, size: usize) {
        const HEADER: usize = 32;
        const SPLITTER: [u8; 4] = *b"SNDI";
        const WAY: [u8; 4] = *b"SNDD";
        const MOST: u32 = 0x4000;
        if v.get(0) != *b"SNDH" {
            return;
        }
        let mut at = HEADER;
        while at + 16 <= size {
            let id = v.u32(at + 4);
            match v.get(at) {
                SPLITTER if id < MOST => {
                    let count = (v.u32(at + 12) as usize).min((size - at) / 4);
                    let id = id as usize;
                    self.all.resize(self.all.len().max(id + 1), Vec::new());
                    self.all[id] = (0..count).map(|i| v.u32(at + 16 + i * 4)).collect();
                    at += 16 + count * 4;
                }
                WAY if id < MOST => {
                    const NOWHERE: Way = Way { mix: u32::MAX, used: false, gains: [0.0; MIX_BUFFERS] };
                    let id = id as usize;
                    self.ways.resize(self.ways.len().max(id + 1), NOWHERE);
                    self.ways[id] = Way {
                        mix: v.u32(at + 104),
                        gains: std::array::from_fn(|i| v.f32(at + 8 + i * 4)),
                        used: false,
                    };
                    // Later versions have filters in front of this.
                    let next = (at + 108..size.min(at + 0x90)).step_by(4).find(|&i| v.get(i) == WAY);
                    let is_long = next.map_or(size - at, |n| n - at) >= 0x90;
                    self.ways[id].used = v.u8(at + if is_long { 132 } else { 108 }) != 0;
                    at += 112;
                }
                _ => at += 4,
            }
        }
    }

    /// The ways of a splitter in order, with their places in it.
    pub fn ways(&self, id: u32) -> impl Iterator<Item = (usize, &Way)> {
        let ways = self.all.get(id as usize).map_or(&[][..], |w| w);
        let ways = ways.iter().enumerate().filter_map(|(i, &way)| Some((i, self.ways.get(way as usize)?)));
        ways.filter(|(_, w)| w.used)
    }

    pub fn has(&self, id: u32) -> bool {
        self.ways(id).next().is_some()
    }
}
