// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/tests/vp8.rs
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

//! VP8, handed over as on a console.

mod console;

use console::{Console, Setup, PITCH};

#[test]
fn every_frame_is_right() {
    let film = include_bytes!("films/small.vp8.ivf");
    let (mut console, mut direct) = (Console::new(), vp8_decoder::Decoder::new());
    let frames = console::frames(film);
    assert!(frames.len() > 20);
    for (i, data) in frames.iter().enumerate() {
        let word = u32::from_le_bytes([data[0], data[1], data[2], 0]);
        let is_key = word & 1 == 0;
        let mut setup = Setup::new();
        setup.u16(0x38, 176);
        setup.u16(0x3a, 144);
        setup.u8(0x3c, is_key as u8);
        setup.u8(0x3d, (word >> 1 & 7) as u8);
        setup.u32(0x40, word >> 5);
        let rest = &data[if is_key { 10 } else { 3 }..];
        setup.u32(0x48, rest.len() as u32);
        setup.u32(0x4c, PITCH as u32 / 16);
        console.decode(5, &setup, rest, &[], &[(3, i % 4)]);
        if let Some(p) = direct.decode(data).unwrap() {
            console.check(i % 4, [p.y, p.u, p.v], [p.y_stride, p.uv_stride, p.uv_stride], &format!("frame {i}"));
        }
    }
}
