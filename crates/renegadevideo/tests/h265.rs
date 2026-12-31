// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/tests/h265.rs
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

//! H.265, handed over as on a console.

mod console;

use console::{Console, Setup, PITCH};
use rusty_h265::bits::BitReader;
use rusty_h265::nal::{unescape, NalHeader};
use rusty_h265::ps::{parse_pps, parse_sps, Pps, ShortTermRps, Sps};
use rusty_h265::slice::{parse_slice_header, SliceHeader};
use rusty_h265::Decoder;

const PLACES: usize = 16;

/// The bits from behind the type of a slice to behind its references.
fn skipped(sh: &SliceHeader, sps: &Sps, pps: &Pps) -> u32 {
    assert!(!sps.long_term_ref_pics_present);
    let sets = sps.st_rps.len().next_power_of_two().trailing_zeros();
    let set = if sh.short_term_ref_pic_set_sps_flag { sets } else { sh.st_rps_bits };
    pps.output_flag_present as u32 + sps.log2_max_poc_lsb as u32 + 1 + set
}

fn describe(sps: &Sps, pps: &Pps) -> Setup {
    let mut s = Setup::new();
    let flag = |on: bool| (on as u32, 1);
    let deep = sps.bit_depth_luma > 8;
    s.u8(0x42, deep as u8);
    s.u32(0x44, PITCH as u32);
    s.u16(0x58, sps.width as u16);
    s.u16(0x5a, sps.height as u16);
    let sizes = [sps.log2_min_cb_size, sps.log2_ctb_size, sps.log2_min_tb_size, sps.log2_max_tb_size].map(|v| (v as u32, 4));
    let depths = [(1, 4), (sps.bit_depth_luma as u32, 4), (sps.bit_depth_chroma as u32, 4)];
    s.parts(0x5c, &[&depths[..], &sizes].concat());
    let raw = [sps.pcm_bit_depth_luma, sps.pcm_bit_depth_chroma, sps.log2_min_pcm_cb_size, sps.log2_max_pcm_cb_size];
    let start = [
        (sps.max_transform_hierarchy_depth_inter as u32, 3), (sps.max_transform_hierarchy_depth_intra as u32, 3),
        flag(sps.scaling_list_enabled), flag(sps.amp_enabled), flag(sps.sao_enabled), flag(sps.pcm_enabled),
    ];
    let end = [flag(sps.pcm_loop_filter_disabled), flag(sps.temporal_mvp_enabled), flag(sps.strong_intra_smoothing_enabled)];
    s.parts(0x60, &[&start[..], &raw.map(|v| (v as u32, 4)), &end].concat());
    s.parts(0x64, &[
        flag(pps.dependent_slice_segments_enabled), flag(pps.output_flag_present), (pps.num_extra_slice_header_bits as u32, 3),
        flag(pps.sign_data_hiding_enabled), flag(pps.cabac_init_present), (pps.num_ref_idx_l0_default_active as u32, 4),
        (pps.num_ref_idx_l1_default_active as u32, 4), ((pps.init_qp + 6 * (sps.bit_depth_luma as i32 - 8)) as u32, 7),
        flag(pps.constrained_intra_pred), flag(pps.transform_skip_enabled), flag(pps.cu_qp_delta_enabled),
        (pps.diff_cu_qp_delta_depth as u32, 2),
    ]);
    [pps.cb_qp_offset, pps.cr_qp_offset, pps.beta_offset_div2 * 2, pps.tc_offset_div2 * 2]
        .iter().enumerate().for_each(|(i, &v)| s.u8(0x68 + i, v as u8));
    assert!(!pps.tiles_enabled);
    s.parts(0x6c, &[
        flag(pps.slice_chroma_qp_offsets_present), flag(pps.weighted_pred), flag(pps.weighted_bipred),
        flag(pps.transquant_bypass_enabled), flag(false), flag(pps.entropy_coding_sync_enabled), (0, 10),
        flag(pps.loop_filter_across_tiles_enabled), flag(pps.loop_filter_across_slices_enabled),
        flag(pps.deblocking_filter_control_present), flag(pps.deblocking_filter_override_enabled),
        flag(pps.deblocking_filter_disabled), flag(pps.lists_modification_present), (pps.log2_parallel_merge_level as u32, 3),
        flag(pps.slice_segment_header_extension_present),
    ]);
    s
}

/// The usual tables of the codec, line after line.
fn usual_tables() -> Vec<u8> {
    const INTRA: [u8; 64] = [
        16, 16, 16, 16, 17, 18, 21, 24, 16, 16, 16, 16, 17, 19, 22, 25, 16, 16, 17, 18, 20, 22, 25, 29, 16, 16, 18, 21, 24, 27,
        31, 36, 17, 17, 20, 24, 30, 35, 41, 47, 18, 19, 22, 27, 35, 44, 54, 65, 21, 22, 25, 31, 41, 54, 70, 88, 24, 25, 29, 36,
        47, 65, 88, 115,
    ];
    const INTER: [u8; 64] = [
        16, 16, 16, 16, 17, 18, 20, 24, 16, 16, 16, 17, 18, 20, 24, 25, 16, 16, 17, 18, 20, 24, 25, 28, 16, 17, 18, 20, 24, 25,
        28, 33, 17, 18, 20, 24, 25, 28, 33, 41, 18, 20, 24, 25, 28, 33, 41, 54, 20, 24, 25, 28, 33, 41, 54, 71, 24, 25, 28, 33,
        41, 54, 71, 91,
    ];
    let mut out = vec![16; 0x10 + 6 * 16];
    (0..14).for_each(|i| out.extend(if i < 12 && i % 6 < 3 || i == 12 { INTRA } else { INTER }));
    out
}

/// Keeps track of references, as a driver does.
#[derive(Default)]
struct Kept {
    places: [Option<i32>; PLACES],
    /// Where the order of showing was at the last picture that others count from.
    base: i32,
}

fn check(film: &[u8], least: usize) {
    let (mut console, mut direct) = (Console::new(), Decoder::new());
    let (mut sps, mut pps) = (None, None);
    let mut kept = Kept::default();
    let mut slices: Vec<&[u8]> = Vec::new();
    let mut checked = 0;
    let units = console::units(film);
    let is_first = |unit: &[u8]| unit[0] >> 1 & 63 < 32 && unit[2] & 0x80 != 0;
    for (i, &unit) in units.iter().enumerate() {
        direct.push_nal(unit, None).unwrap();
        match unit[0] >> 1 & 63 {
            33 => sps = Some(parse_sps(&unescape(&unit[2..]).data).unwrap()),
            34 => pps = Some(parse_pps(&unescape(&unit[2..]).data).unwrap()),
            0..=31 => slices.push(unit),
            _ => {}
        }
        let is_whole = !slices.is_empty() && units.get(i + 1).is_none_or(|&next| next[0] >> 1 & 63 >= 32 || is_first(next));
        if !is_whole {
            continue;
        }
        let (sps, pps) = (sps.as_ref().unwrap(), pps.as_ref().unwrap());
        let header = NalHeader::parse(slices[0]).unwrap();
        let rbsp = unescape(&slices[0][2..]);
        let find = |_| Some((sps, pps));
        let sh = parse_slice_header(&mut BitReader::new(&rbsp.data), &header, &find, None, None).unwrap();
        let is_start = header.nal_type.is_idr();
        let around = 1 << sps.log2_max_poc_lsb;
        let near = |lsb: i32| lsb + (kept.base - lsb + around / 2).div_euclid(around) * around;
        let now = if is_start { 0 } else { near(sh.poc_lsb as i32) };
        if header.temporal_id == 0 && !header.nal_type.is_rasl() && !header.nal_type.is_sub_layer_non_ref() {
            kept.base = now;
        }

        let mut s = describe(sps, pps);
        let set = if is_start { ShortTermRps::default() } else { sh.st_rps.clone() };
        let all: Vec<_> = set.neg.iter().chain(&set.pos).copied().collect();
        kept.places.iter_mut().for_each(|p| *p = p.filter(|p| all.iter().any(|r| now + r.0 == *p)));
        let used = all.iter().filter(|r| r.1).map(|r| kept.places.iter().position(|p| *p == Some(now + r.0)).unwrap());
        let used: Vec<usize> = used.collect();
        let current = kept.places.iter().position(Option::is_none).unwrap();
        for (i, place) in kept.places.iter().enumerate() {
            // Empty places have what another one has.
            let any = used.first().map_or(0, |&u| now - kept.places[u].unwrap());
            s.u16(0x94 + i * 2, place.map_or(any, |p| now - p) as u16);
        }
        s.u16(0x94 + current * 2, 0);
        s.u8(0x70, used.len() as u8);
        used.iter().cycle().take(PLACES).enumerate().for_each(|(i, &u)| s.u8(0x74 + i, u as u8));
        s.u8(0xb4, is_start as u8);
        s.u8(0xb6, current as u8);
        s.u16(0xb8, if is_start { 0 } else { skipped(&sh, sps, pps) as u16 });
        kept.places[current] = Some(now);
        let stream = console::join(slices.drain(..));
        s.u32(0x30, stream.len() as u32);
        let surfaces: Vec<_> = (0..PLACES).map(|i| (i, i)).collect();
        // Skipped for the first pictures would be fine, but these films start with a whole one.
        console.decode(7, &s, &stream, &[(0x580, usual_tables())], &surfaces);

        let want = direct.finish().unwrap();
        let bits = sps.bit_depth_luma as u32;
        let bytes = if bits > 8 { 2 } else { 1 };
        let plane = |i: usize| -> Vec<u8> {
            let samples = want.planes[i].data.iter();
            if bytes == 2 { samples.flat_map(|v| (v << (16 - bits)).to_le_bytes()).collect() } else { samples.map(|&v| v as u8).collect() }
        };
        let planes = [plane(0), plane(1), plane(2)];
        let strides = [0, 1, 2].map(|i| want.planes[i].stride * bytes);
        console.check_deep(current, [&planes[0], &planes[1], &planes[2]], strides, bytes, &format!("picture {now}"));
        checked += 1;
    }
    assert!(checked >= least, "{checked}");
}

#[test]
fn every_picture_is_right() {
    check(include_bytes!("films/small.h265"), 21);
}

#[test]
fn deep_colors_are_right() {
    check(include_bytes!("films/deep.h265"), 21);
}
