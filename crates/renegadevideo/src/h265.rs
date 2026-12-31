// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/h265.rs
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

//! H.265, also named HEVC. As with H.264, the slices are there and the headers before them are not. Slices also point into
//! those headers to say what they refer to, which the console gets as a list of pictures instead.

mod headers;
mod order;
mod scaling;

use rusty_h265::{Decoder, GivenReferences};

use crate::bits::{units, Reader};
use crate::fields::Fields;
use crate::nvdec::{block, Work};
use crate::planes::{Picture, Plane, Samples};
use order::Order;

#[derive(Default)]
pub struct Film {
    decoder: Decoder,
    /// The headers that the decoder has, which rarely change.
    headers: Vec<u8>,
    order: Order,
}

const TILES: u32 = 0x584;
const SCALING: u32 = 0x580;

/// The number of the picture headers that a slice points to.
fn number(slice: &[u8]) -> u32 {
    const FIRST_WHOLE: u8 = 16;
    const LAST_WHOLE: u8 = 23;
    let kind = slice.first().copied().unwrap_or(0) >> 1 & 63;
    let mut reader = Reader::new(slice.get(2..).unwrap_or_default());
    reader.flag();
    if (FIRST_WHOLE..=LAST_WHOLE).contains(&kind) {
        reader.flag();
    }
    reader.ue()
}

impl Film {
    pub fn decode(&mut self, work: &Work) -> Result<(), String> {
        const LAST_SLICE: u8 = 21;
        let fields = Fields(&work.setup);
        let stream = work.stream(fields.u32(0x30)).ok_or("The film is not there")?;
        let is_slice = |unit: &&[u8]| unit.first().is_some_and(|&h| h >> 1 & 63 <= LAST_SLICE);
        let first = units(&stream).find(is_slice).ok_or("There is no slice")?;

        let scaling = scaling::read(work, &fields, SCALING);
        let headers = headers::write(&fields, number(first), scaling.as_ref(), &headers::tiles(work, &fields, TILES))?;
        if headers != self.headers {
            self.headers.clear();
            self.decoder.push_annexb(&headers, None).map_err(|error| format!("H.265 headers: {error}"))?;
            self.headers = headers;
        }
        let (poc, references) = self.order.next(&fields);
        self.decoder.give_references(Some(GivenReferences {
            poc,
            skip: fields.u16(0xb8) as u32,
            short_term: references.short_term,
            long_term: references.long_term,
        }));
        let pushed = self.decoder.push_annexb(&stream, None);
        // What was decoded before an error is still worth showing.
        let picture = self.decoder.finish();
        pushed.map_err(|error| format!("H.265: {error}"))?;
        let Some(picture) = picture else { return Ok(()) };

        let deep = picture.bit_depth_luma > 8;
        let is_deep = deep && fields.u8(0x42) == 1;
        let pitch = fields.u32(0x44) as usize * if is_deep { 2 } else { 1 };
        let target = work.target(fields.u8(0xb6) as usize, pitch, block(fields.u8(0x40) as u32));
        let plane = |i: usize| {
            let bits = if i == 0 { picture.bit_depth_luma } else { picture.bit_depth_chroma };
            Plane { samples: Samples::Words(&picture.planes[i].data, bits as u32), stride: picture.planes[i].stride }
        };
        let (width, height) = (picture.planes[0].width, picture.planes[0].height);
        let whole = Picture { width, height, planes: [0, 1, 2].map(plane), is_deep };
        target.store(work.memory, &whole).ok_or_else(|| format!("There is no place for the picture: {target:x?}"))
    }
}
