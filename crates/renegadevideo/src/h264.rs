// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/h264.rs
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

//! H.264. The slices are there as they were in the film, but what comes before them in a stream is not: the console gets
//! its values in a structure. They are written as headers again, which the decoder wants.

mod headers;

use rusty_h264_decoder::Decoder;

use crate::bits::{units, Reader};
use crate::fields::Fields;
use crate::nvdec::{block, Work};
use crate::planes::{Picture, Plane, Samples};
use headers::Values;

#[derive(Default)]
pub struct Film {
    decoder: Decoder,
    /// The headers that the decoder has, which rarely change.
    headers: Vec<u8>,
}

/// The number of the picture headers that a slice points to.
fn number(slice: &[u8]) -> u32 {
    let mut reader = Reader::new(slice.get(1..).unwrap_or_default());
    // Where the slice starts, and its type.
    reader.ue();
    reader.ue();
    reader.ue()
}

impl Film {
    pub fn decode(&mut self, work: &Work) -> Result<(), String> {
        const SLICE: u8 = 1;
        const WHOLE_SLICE: u8 = 5;
        let fields = Fields(&work.setup);
        let values = Values::read(&fields);
        let stream = work.stream(fields.u32(0x48)).ok_or("The film is not there")?;
        let is_slice = |unit: &&[u8]| unit.first().is_some_and(|&h| matches!(h & 31, SLICE | WHOLE_SLICE));
        let first = units(&stream).find(is_slice).ok_or("There is no slice")?;

        let headers = values.write(number(first));
        let is_new = headers != self.headers;
        if !values.is_second_field {
            let is_there = values.references();
            self.decoder.keep_references(|number, is_long| is_there.contains(&(number, is_long)));
        }
        let all = if is_new { [&headers[..], &stream].concat() } else { stream };
        self.headers = headers;
        let frame = self.decoder.decode(&all).map_err(|error| {
            // It may have missed the headers.
            self.headers.clear();
            format!("H.264: {error:?}")
        })?;
        // The first of two fields has nothing to show yet.
        let Some(frame) = frame else { return Ok(()) };
        let (width, height) = (frame.width, frame.height);
        let plane = |data, stride| Plane { samples: Samples::Bytes(data), stride };
        let half = width.div_ceil(2);
        let planes = [plane(&frame.y[..], width), plane(&frame.u[..], half), plane(&frame.v[..], half)];
        let mut target = work.target(values.current, values.pitch, block(fields.u32(0x6c)));
        target.luma += (fields.u32(0x9c) as u64) << 8;
        target.chroma += (fields.u32(0xa8) as u64) << 8;
        let stored = target.store(work.memory, &Picture { width, height, planes, is_deep: false });
        self.decoder.recycle_frame(frame);
        stored.ok_or_else(|| format!("There is no place for the picture: {target:x?}"))
    }
}
