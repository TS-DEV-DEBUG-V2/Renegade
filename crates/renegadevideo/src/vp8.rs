// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/vp8.rs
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

//! VP8. Only the first few bytes of each frame are missing, which are its size and whether it stands for itself.

use vp8_decoder::Decoder;

use crate::fields::Fields;
use crate::nvdec::{block, Work};
use crate::planes::{Picture, Plane, Samples};

#[derive(Default)]
pub struct Film(Decoder);

/// Of the four pictures that the console has for a film, the one that is decoded. The others are the golden one, the
/// alternative, and the last.
const CURRENT: usize = 3;

/// The first bytes of a frame.
fn start(is_key: bool, version: u8, first_part: u32, width: u16, height: u16) -> Vec<u8> {
    const IS_SHOWN: u32 = 1 << 4;
    let word = !is_key as u32 | (version as u32 & 7) << 1 | IS_SHOWN | first_part << 5;
    let mut out = word.to_le_bytes()[..3].to_vec();
    if is_key {
        out.extend([0x9d, 0x01, 0x2a]);
        out.extend(width.to_le_bytes());
        out.extend(height.to_le_bytes());
    }
    out
}

impl Film {
    pub fn decode(&mut self, work: &Work) -> Result<(), String> {
        let fields = Fields(&work.setup);
        let (width, height) = (fields.u16(0x38), fields.u16(0x3a));
        let mut data = start(fields.u8(0x3c) != 0, fields.u8(0x3d), fields.u32(0x40), width, height);
        data.extend(work.stream(fields.u32(0x48)).ok_or("The film is not there")?);
        let frame = self.0.decode(&data).map_err(|error| format!("VP8: {error}"))?;
        let Some(frame) = frame else { return Ok(()) };
        let plane = |data, stride| Plane { samples: Samples::Bytes(data), stride };
        let planes = [plane(frame.y, frame.y_stride), plane(frame.u, frame.uv_stride), plane(frame.v, frame.uv_stride)];
        let picture = Picture { width: frame.width as usize, height: frame.height as usize, planes, is_deep: false };
        let mut target = work.target(CURRENT, fields.u32(0x4c) as usize * 16, block(fields.u8(0x3e) as u32));
        target.luma += (fields.u32(0x5c) as u64) << 8;
        target.chroma += (fields.u32(0x68) as u64) << 8;
        target.store(work.memory, &picture).ok_or_else(|| format!("There is no place for the picture: {target:x?}"))
    }
}

#[test]
fn frames_start_as_they_should() {
    assert_eq!(start(true, 0, 0x1234, 176, 144), [0x90, 0x46, 0x02, 0x9d, 0x01, 0x2a, 176, 0, 144, 0]);
    assert_eq!(start(false, 1, 1, 176, 144), [0x33, 0, 0]);
}
