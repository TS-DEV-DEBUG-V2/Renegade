// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/looked.rs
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

//! What came out when a texture was looked for before. Working out where all of its sizes are takes a while, and most draws
//! use textures that others used too.

use rustc_hash::FxHashMap;

use super::*;

/// The descriptions of the texture and its sampler, and how the shader uses it.
pub(super) type Description = ([u32; 8], [u32; 8], Shape);

struct Entry {
    found: Found,
    /// Where it is, as GPU address and as place in memory, and its size.
    start: u64,
    place: u64,
    raw: usize,
    /// What was drawn there. Only asked for textures that can be a surface.
    surface: Option<Kind>,
    /// When it was put together from surfaces, if it was.
    composed: Option<u64>,
}

#[derive(Default)]
pub(super) struct Looked(FxHashMap<Description, Entry>);

impl ThreeD {
    /// The same texture as before, if nothing changed that matters.
    pub(super) fn looked(&mut self, host: &mut dyn Host, description: &Description) -> Option<Found> {
        let entry = self.looked.0.get(description)?;
        if host.locate(entry.start) != Some(entry.place) {
            return None;
        }
        let key = entry.found.key;
        let is_simple = key.layers == 1 && key.levels == 1 && !key.is_volume;
        let renderer = host.renderer()?;
        if let Some(time) = entry.composed {
            return renderer.is_still(entry.place, entry.raw.max(1) as u64, time).then_some(entry.found);
        }
        if is_simple {
            // Something else may be drawn there by now that looks the same to shaders.
            let fits = entry.surface.is_none() || renderer.can_be(key.at, [key.width, key.height], key.format);
            if !fits || renderer.surface(key.at) != entry.surface {
                return None;
            }
            if entry.surface.is_some() {
                return Some(entry.found);
            }
        } else if renderer.has_surfaces(entry.place, entry.raw.max(1) as u64) {
            return None;
        }
        // It comes from memory.
        if self.storage.has_changes() && self.storage.may_touch(entry.place, entry.start, entry.raw as u64) {
            return None;
        }
        let known = self.textures.get_mut(&key)?;
        if known.0 .0 != self.list || !host.unwritten(entry.start, entry.raw, known.0 .1) {
            let right = (self.list, host.writes());
            if !host.unchanged(entry.start, entry.raw, known.2) {
                return None;
            }
            known.0 = right;
        }
        Some(entry.found)
    }

    /// The same for a texture that only has what was drawn, and was put together just now.
    pub(super) fn remember_composed(&mut self, host: &mut dyn Host, description: Description, found: Found, start: u64, place: u64, raw: usize) {
        let time = host.renderer().map(|r| r.time());
        self.remember(description, found, start, place, raw, None);
        if let Some(entry) = self.looked.0.get_mut(&description) {
            entry.composed = time;
        }
    }

    pub(super) fn remember(&mut self, description: Description, found: Found, start: u64, place: u64, raw: usize, surface: Option<Kind>) {
        const MOST: usize = 1 << 14;
        if self.looked.0.len() >= MOST {
            self.looked.0.clear();
        }
        self.looked.0.insert(description, Entry { found, start, place, raw, surface, composed: None });
    }
}
