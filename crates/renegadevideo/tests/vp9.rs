// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/tests/vp9.rs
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

//! VP9, handed over as on a console.

mod console;

use console::{Console, Setup, PITCH};
use rusty_vp9::{Error, Probabilities, Vp9Decoder};

/// The table that the hardware reads, written the way it is described: part after part.
fn table(p: &Probabilities, tree: [u8; 7], same: [u8; 3]) -> Vec<u8> {
    let mut out = vec![0; 903];
    out.extend(tree);
    out.extend(same);
    out.resize(1024, 0);
    p.inter_mode.iter().for_each(|m| out.extend([m[0], m[1], m[2], 0]));
    out.extend(p.is_inter);
    p.uv_mode.iter().for_each(|m| out.extend(&m[..8]));
    out.extend(p.tx_8x8.as_flattened());
    out.extend(p.tx_16x16.as_flattened());
    out.extend(p.tx_32x32.as_flattened());
    out.extend(p.y_mode.map(|m| m[8]));
    p.y_mode.iter().for_each(|m| out.extend(&m[..8]));
    out.extend([0; 64]);
    p.partition.iter().for_each(|m| out.extend([m[0], m[1], m[2], 0]));
    out.extend(p.uv_mode.map(|m| m[8]));
    out.extend(p.filter.as_flattened());
    out.extend(p.comp_mode);
    out.extend(p.skip);
    out.push(0);
    out.extend(p.joints);
    out.extend(p.sign);
    out.extend(p.class0);
    out.extend(p.fraction.as_flattened());
    out.extend(p.class0_high);
    out.extend(p.high);
    out.extend(p.classes.as_flattened());
    out.extend(p.class0_fraction.as_flattened().as_flattened());
    out.extend(p.bits.as_flattened());
    assert_eq!(out.len(), 1024 + 384);
    out.extend(p.single_ref.as_flattened());
    out.extend(p.comp_ref);
    out.extend([0; 17]);
    let all = p.coefficients.as_flattened().as_flattened().as_flattened().as_flattened();
    all.iter().for_each(|c| out.extend([c[0], c[1], c[2], 0]));
    out
}

/// Several frames can be in one packet, with their sizes at the end.
fn split(data: &[u8]) -> Vec<&[u8]> {
    let mark = data[data.len() - 1];
    if mark & 0xe0 != 0xc0 {
        return vec![data];
    }
    let (count, bytes) = ((mark & 7) as usize + 1, (mark >> 3 & 3) as usize + 1);
    let sizes = &data[data.len() - 1 - count * bytes..data.len() - 1];
    let mut rest = data;
    let size = |s: &[u8]| s.iter().rev().fold(0, |v, &b| v << 8 | b as usize);
    sizes.chunks(bytes).map(|s| rest.split_off(..size(s)).unwrap()).collect()
}

#[test]
fn every_frame_is_right() {
    let film = include_bytes!("films/small.vp9.ivf");
    let (mut console, mut direct) = (Console::new(), Vp9Decoder::new());
    // Which surface each of the eight references is.
    let mut references = [0usize; 8];
    let (mut was_shown, mut hidden, mut checked) = (false, 0, 0);
    for data in console::frames(film).into_iter().flat_map(split) {
        let read = direct.read_ahead(data);
        direct.push(data, None).unwrap();
        let shown = direct.next_frame();
        let Ok(read) = read else { continue };
        let h = &read.header;
        assert!(!h.show_existing_frame);
        let current = (0..10).find(|i| !references.contains(i)).unwrap();
        let mut s = Setup::new();
        s.u32(0x30, (data.len() - read.start) as u32);
        s.u16(0x60, h.width as u16);
        s.u16(0x62, h.height as u16);
        s.u16(0x64, PITCH as u16);
        s.u8(0x68, h.key_frame as u8 | (h.error_resilient as u8) << 3 | (was_shown as u8) << 4 | (h.intra_only as u8) << 5);
        (0..3).for_each(|i| s.u8(0x6d + i, h.ref_sign_bias[i] as u8));
        let values = [
            h.loop_filter_level as i32, h.loop_filter_sharpness as i32, h.base_q_idx as i32, h.delta_q_y_dc, h.delta_q_uv_ac,
            h.delta_q_uv_dc, h.lossless as i32, read.transform as i32, h.allow_high_precision_mv as i32, h.interp_filter as i32,
            read.references as i32, 0, 0, 0, h.tile_cols_log2 as i32, h.tile_rows_log2 as i32, h.seg_enabled as i32,
            h.seg_update_map as i32, h.seg_temporal_update as i32, h.seg_abs_delta as i32,
        ];
        values.iter().enumerate().for_each(|(i, &v)| s.u8(0x70 + i, v as u8));
        for i in 0..32 {
            s.u8(0x84 + i, h.seg_feature_enabled[i / 4][i % 4] as u8);
            s.u16(0xa4 + i * 2, h.seg_feature_data[i / 4][i % 4] as u16);
        }
        s.u8(0xe4, h.lf_delta_enabled as u8);
        (0..4).for_each(|i| s.u8(0xe5 + i, h.lf_ref_deltas[i] as u8));
        (0..2).for_each(|i| s.u8(0xe9 + i, h.lf_mode_deltas[i] as u8));
        s.parts(0xf0, &[(0, 1), (8, 4)]);
        let probabilities = table(&read.probabilities, h.seg_tree_probs, h.seg_pred_probs);
        let used = h.ref_frame_idx.map(|i| references[i]);
        let places = [(0, used[0]), (1, used[1]), (2, used[2]), (3, current)];
        console.decode(9, &s, &data[read.start..], &[(0x5c0, probabilities)], &places);
        was_shown = h.show_frame;
        let refreshed = if h.key_frame { 0xff } else { h.refresh_frame_flags };
        (0..8).filter(|i| refreshed >> i & 1 != 0).for_each(|i| references[i] = current);
        match shown {
            Ok(f) => {
                let planes = [0, 1, 2].map(|i| &f.planes[i][..]);
                console.check(current, planes, [0, 1, 2].map(|i| f.strides[i]), &format!("frame {checked}"));
                checked += 1;
            }
            Err(Error::Again) => hidden += 1,
            Err(error) => panic!("{error}"),
        }
    }
    assert!(checked > 18 && hidden > 0, "{checked} and {hidden}");
}
