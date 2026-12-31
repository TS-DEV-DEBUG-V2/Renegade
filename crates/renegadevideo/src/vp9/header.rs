// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/vp9/header.rs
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

//! The headers of a VP9 frame, from the structure that describes it.

use rusty_vp9::FrameHeader;

use crate::fields::Fields;

pub fn read(fields: &Fields) -> FrameHeader {
    let flags = fields.u8(0x68);
    let flag = |i: u32| flags >> i & 1 != 0;
    let bias = |i: usize| fields.u8(0x6c + i) != 0;
    let mut more = fields.parts(0xf0);
    let _external = more.flag();
    let bit_depth = more.next(4).max(8);
    let (width, height) = (fields.u16(0x60) as u32, fields.u16(0x62) as u32);
    FrameHeader {
        profile: if bit_depth > 8 { 2 } else { 0 },
        key_frame: flag(0),
        show_frame: true,
        error_resilient: flag(3),
        intra_only: flag(5) && !flag(0),
        bit_depth,
        subsampling_x: 1,
        subsampling_y: 1,
        width,
        height,
        sized: true,
        lossless: fields.u8(0x76) != 0,
        base_q_idx: fields.u8(0x72) as u32,
        delta_q_y_dc: fields.i8(0x73) as i32,
        delta_q_uv_ac: fields.i8(0x74) as i32,
        delta_q_uv_dc: fields.i8(0x75) as i32,
        loop_filter_level: fields.u8(0x70) as u32,
        loop_filter_sharpness: fields.u8(0x71) as u32,
        lf_delta_enabled: fields.u8(0xe4) != 0,
        lf_ref_deltas: std::array::from_fn(|i| fields.i8(0xe5 + i) as i32),
        lf_mode_deltas: std::array::from_fn(|i| fields.i8(0xe9 + i) as i32),
        tile_cols_log2: fields.u8(0x7e) as u32,
        tile_rows_log2: fields.u8(0x7f) as u32,
        ref_frame_idx: [0, 1, 2],
        // The first one is for blocks that refer to nothing.
        ref_sign_bias: [bias(1), bias(2), bias(3)],
        allow_high_precision_mv: fields.u8(0x78) != 0,
        interp_filter: fields.u8(0x79) as u32,
        seg_enabled: fields.u8(0x80) != 0,
        seg_update_map: fields.u8(0x81) != 0,
        seg_temporal_update: fields.u8(0x82) != 0,
        seg_abs_delta: fields.u8(0x83) != 0,
        seg_feature_enabled: std::array::from_fn(|i| std::array::from_fn(|j| fields.u8(0x84 + i * 4 + j) != 0)),
        seg_feature_data: std::array::from_fn(|i| std::array::from_fn(|j| fields.i16(0xa4 + (i * 4 + j) * 2) as i32)),
        ..FrameHeader::default()
    }
}
