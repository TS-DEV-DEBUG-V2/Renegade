// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/summary.rs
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

//! What draws ask about a shader again and again, worked out once.

use std::sync::OnceLock;

use super::*;

#[derive(Debug)]
pub(super) struct Summary {
    attributes: Vec<u32>,
    regions: Vec<(u32, u32)>,
    /// A bit for each constant buffer that it reads, without that for handles of textures.
    buffers: u32,
    /// Whether it also reads the one for those.
    has_handles: bool,
}

/// Empty in every copy, as those may still change.
#[derive(Default, Debug)]
pub(super) struct Kept(OnceLock<Summary>);

impl Clone for Kept {
    fn clone(&self) -> Kept {
        Kept::default()
    }
}

impl Shader {
    fn summary(&self) -> &Summary {
        self.summary.0.get_or_init(|| {
            let handles = || self.textures.iter().map(|t| t.handle).chain(self.images.iter().map(|i| i.handle));
            let of_handles = handles().flat_map(|h| [h.buffer, h.sampler.map(|s| s.0)]).flatten();
            let regions = self.regions();
            let all = self.constants.keys().copied().chain(regions.iter().map(|r| r.0)).chain(of_handles);
            Summary {
                attributes: attributes(self),
                buffers: all.fold(0, |all, b| all | 1 << (b & 31)),
                has_handles: handles().any(|h| h.buffer.is_none()),
                regions,
            }
        })
    }

    /// The same as `attributes`, for a program that is finished.
    pub fn known_attributes(&self) -> &[u32] {
        &self.summary().attributes
    }

    /// The same as `regions`, for a program that is finished.
    pub fn known_regions(&self) -> &[(u32, u32)] {
        &self.summary().regions
    }

    /// A bit for each constant buffer that a finished program reads. `handles` is the one with textures.
    pub fn buffers(&self, handles: u32) -> u32 {
        let summary = self.summary();
        summary.buffers | if summary.has_handles { 1 << (handles & 31) } else { 0 }
    }
}

#[test]
fn finds_every_buffer() {
    let handle = |buffer| Handle { buffer, word: 8, sampler: Some((3, 1)) };
    let image = |buffer| Texture { handle: handle(buffer), shape: Shape::Flat, sampling: Sampling::Plain };
    let mut shader = Shader { constants: BTreeMap::from([(1, 16), (5, 32)]), ..Default::default() };
    assert_eq!(shader.buffers(2), 0b10_0010);
    shader.textures = vec![image(None), image(Some(4))];
    let copy = shader.clone();
    assert_eq!((copy.buffers(2), copy.buffers(7)), (0b11_1110, 0b1011_1010));
}
