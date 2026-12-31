// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/vp9.rs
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

//! VP9. The console gets the values of both headers and all probabilities, which its driver works out, and only the tiles
//! of the film itself.

mod header;
mod probabilities;

use rusty_vp9::{decode_given, Carried, Given, Pixels};

use crate::fields::Fields;
use crate::load;
use crate::nvdec::{block, Work};
use crate::planes::{Picture, Plane, Samples};

#[derive(Default)]
pub struct Film {
    /// The latest pictures, by where they are. Later ones refer to them, and memory has them in another form.
    pictures: Vec<(u64, Pixels)>,
    carried: Carried,
    size: (u32, u32),
    /// The frame before had no vectors that could be of use.
    was_intra: bool,
}

/// More than a film can refer to. Programs reuse memory, so old ones are replaced.
const KEPT: usize = 10;
/// The pictures at the first three places are the last one, the golden one and the alternative.
const CURRENT: usize = 3;
const PROBABILITIES: u32 = 0x5c0;

impl Film {
    fn picture(&self, at: u64) -> Option<Pixels> {
        self.pictures.iter().find(|p| p.0 == at).map(|p| p.1.clone())
    }

    pub fn decode(&mut self, work: &Work) -> Result<(), String> {
        let fields = Fields(&work.setup);
        let tiles = work.stream(fields.u32(0x30)).ok_or("The film is not there")?;
        let table = work.registers.address(PROBABILITIES);
        let table = load(work.memory, table, probabilities::SIZE).ok_or("The probabilities are not there")?;
        let table = Fields(&table);
        let mut header = header::read(&fields);
        let probabilities = probabilities::read(&table);
        (header.seg_tree_probs, header.seg_pred_probs) = probabilities::segments(&table);
        let is_intra = header.key_frame || header.intra_only;

        let pitch = fields.u16(0x64) as usize * if header.bit_depth > 8 { 2 } else { 1 };
        let target = |i| work.target(i, pitch, block(fields.u8(0x40) as u32));
        let was_shown = fields.u8(0x68) >> 4 & 1 != 0;
        let size = (header.width, header.height);
        if is_intra || header.error_resilient || size != self.size {
            self.carried.forget_segments();
        }
        let given = Given {
            header: &header,
            probabilities: &probabilities,
            transform: if header.lossless { 0 } else { fields.u8(0x77) as usize },
            references: if is_intra { 0 } else { fields.u8(0x7a) as usize },
            tiles: &tiles,
            frames: std::array::from_fn(|i| if is_intra { None } else { self.picture(target(i).luma) }),
            uses_motion: !header.error_resilient && size == self.size && !self.was_intra && was_shown,
        };
        let pixels = decode_given(given, &mut self.carried).map_err(|error| format!("VP9: {error}"))?;
        (self.size, self.was_intra) = (size, is_intra);

        let to = target(CURRENT);
        self.pictures.retain(|p| p.0 != to.luma);
        self.pictures.insert(0, (to.luma, pixels.clone()));
        self.pictures.truncate(KEPT);
        let plane = |i| {
            let (samples, stride, ..) = pixels.plane(i);
            Plane { samples: Samples::Words(samples, pixels.bit_depth()), stride }
        };
        let (_, _, width, height) = pixels.plane(0);
        let picture = Picture { width, height, planes: [0, 1, 2].map(plane), is_deep: pixels.bit_depth() > 8 };
        to.store(work.memory, &picture).ok_or_else(|| format!("There is no place for the picture: {to:x?}"))
    }
}
