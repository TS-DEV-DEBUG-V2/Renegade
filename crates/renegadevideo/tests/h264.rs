// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/tests/h264.rs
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

//! H.264, handed over as on a console.

mod console;

use console::{Console, Setup, PITCH};
use rusty_h264_decoder::{split_access_units, Decoder, Pps, Sps};

/// Tables are written along this path in a film, and line after line on a console.
const ZIGZAG_4: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];

/// What tables are if a film leaves them out, along the same path: first for blocks from within, then for others.
const INTRA_4: [u8; 16] = [
    6, 13, 13, 20, 20, 20, 28, 28, 28, 28, 32, 32, 32, 37, 37, 42,
];
const INTER_4: [u8; 16] = [
    10, 14, 14, 20, 20, 20, 24, 24, 24, 24, 27, 27, 27, 30, 30, 34,
];
const INTRA_8: [u8; 64] = [
    6, 10, 10, 13, 11, 13, 16, 16, 16, 16, 18, 18, 18, 18, 18, 23, 23, 23, 23, 23, 23, 25, 25, 25, 25, 25, 25, 25,
    27, 27, 27, 27, 27, 27, 27, 27, 29, 29, 29, 29, 29, 29, 29, 31, 31, 31, 31, 31, 31, 33, 33, 33, 33, 33, 36, 36,
    36, 36, 38, 38, 38, 40, 40, 42,
];
const INTER_8: [u8; 64] = [
    9, 13, 13, 15, 13, 15, 17, 17, 17, 17, 19, 19, 19, 19, 19, 21, 21, 21, 21, 21, 21, 22, 22, 22, 22, 22, 22, 22,
    24, 24, 24, 24, 24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 27, 27, 27, 27, 27, 27, 28, 28, 28, 28, 28, 30, 30,
    30, 30, 32, 32, 32, 33, 33, 35,
];

fn zigzag_8() -> Vec<usize> {
    let mut all: Vec<(usize, usize)> = (0..64).map(|i| (i % 8, i / 8)).collect();
    all.sort_by_key(|&(x, y)| (x + y, if (x + y) % 2 == 0 { x } else { y }));
    all.iter().map(|&(x, y)| y * 8 + x).collect()
}

fn without_escapes(unit: &[u8]) -> Vec<u8> {
    let (mut out, mut zeros) = (Vec::new(), 0);
    for &b in &unit[1..] {
        if zeros == 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

struct Bits(Vec<u8>, usize);

impl Bits {
    fn take(&mut self, count: usize) -> u32 {
        let bit = |i: usize| (self.0[i / 8] >> (7 - i % 8) & 1) as u32;
        let value = (self.1..self.1 + count).fold(0, |v, i| v << 1 | bit(i));
        self.1 += count;
        value
    }

    fn ue(&mut self) -> u32 {
        let mut zeros = 0;
        while self.take(1) == 0 {
            zeros += 1;
        }
        (1 << zeros) - 1 + self.take(zeros)
    }
}

fn describe(sps: &Sps, pps: &Pps) -> Setup {
    let mut s = Setup::new();
    assert_eq!((sps.pic_order_cnt_type, sps.frame_mbs_only, sps.has_scaling), (0, true, false));
    let values = [
        (0x58, sps.log2_max_pic_order_cnt_lsb - 4), (0x60, 1), (0x64, sps.pic_width_in_mbs as u32),
        (0x68, sps.pic_height_in_mbs as u32), (0x70, pps.entropy_coding_mode_flag as u32),
        (0x74, pps.bottom_field_pic_order_present as u32), (0x78, pps.num_ref_idx_l0_default - 1),
        (0x7c, pps.num_ref_idx_l1_default - 1), (0x80, pps.deblocking_filter_control_present_flag as u32),
        (0x84, pps.redundant_pic_cnt_present_flag as u32), (0x88, pps.transform_8x8_mode_flag as u32), (0x8c, PITCH as u32),
        (0x90, PITCH as u32),
    ];
    values.iter().for_each(|&(at, v)| s.u32(at, v));
    // One that is missing is as the one before, or as usual for the first of its kind.
    let (mut tables, mut large) = ([[16; 16]; 6], [[16; 64]; 2]);
    if pps.pic_scaling_matrix_present {
        for i in 0..6 {
            let usual = if i == 0 { INTRA_4 } else if i == 3 { INTER_4 } else { tables[i - 1] };
            tables[i] = if pps.scaling_present_4x4[i] { pps.scaling_4x4[i] } else { usual };
        }
        for (i, usual) in [INTRA_8, INTER_8].into_iter().enumerate() {
            large[i] = if pps.scaling_present_8x8[i] { pps.scaling_8x8[i] } else { usual };
        }
    }
    for (i, table) in tables.iter().enumerate() {
        ZIGZAG_4.iter().zip(table).for_each(|(&place, &v)| s.u8(0x1c0 + i * 16 + place, v));
    }
    for (i, table) in large.iter().enumerate() {
        zigzag_8().iter().zip(table).for_each(|(&place, &v)| s.u8(0x220 + i * 64 + place, v));
    }
    s
}

fn check(film: &[u8], least: usize) {
    const PLACES: usize = 17;
    let (mut console, mut direct) = (Console::new(), Decoder::new());
    let (mut sps, mut pps) = (None::<Sps>, None::<Pps>);
    // The number of each reference and where it is, the latest last.
    let mut references: Vec<(u32, usize)> = Vec::new();
    let mut checked = 0;
    // The crate has a unit for each slice, so those of a picture are put together.
    let mut pictures: Vec<Vec<u8>> = Vec::new();
    for unit in split_access_units(film) {
        let slice = console::units(unit).into_iter().find(|u| matches!(u[0] & 31, 1 | 5));
        match slice {
            // Its first block is not the first of a picture.
            Some(slice) if slice[1] & 0x80 == 0 => pictures.last_mut().unwrap().extend(unit),
            _ => pictures.push(unit.to_vec()),
        }
    }
    for (index, picture) in pictures.iter().enumerate() {
        let units = console::units(picture);
        for unit in &units {
            match unit[0] & 31 {
                7 => sps = Some(Sps::parse(&without_escapes(unit)).unwrap()),
                8 => pps = Some(Pps::parse(&without_escapes(unit)).unwrap()),
                _ => {}
            }
        }
        let slices: Vec<&[u8]> = units.into_iter().filter(|u| matches!(u[0] & 31, 1 | 5)).collect();
        assert!(!slices.is_empty());
        let (sps, pps) = (sps.as_ref().unwrap(), pps.as_ref().unwrap());
        let (is_start, is_reference) = (slices[0][0] & 31 == 5, slices[0][0] & 0x60 != 0);
        let mut bits = Bits(without_escapes(slices[0]), 0);
        (0..3).for_each(|_| _ = bits.ue());
        let number = bits.take(sps.log2_max_frame_num as usize);
        if is_start {
            references.clear();
        }
        let current = (0..PLACES).find(|p| references.iter().all(|r| r.1 != *p)).unwrap();

        let mut s = describe(sps, pps);
        s.parts(0xb0, &[
            (0, 1), (sps.direct_8x8_inference as u32, 1), (pps.weighted_pred as u32, 1), (pps.constrained_intra_pred_flag as u32, 1),
            (is_reference as u32, 1), (0, 3), (sps.log2_max_frame_num - 4, 4), (1, 2), (0, 2), ((pps.pic_init_qp - 26) as u32, 6),
            (pps.chroma_qp_index_offset as u32, 5), (pps.second_chroma_qp_index_offset as u32, 5),
        ]);
        s.parts(0xb4, &[(pps.weighted_bipred_idc as u32, 2), (current as u32, 7), (current as u32 % 17, 5), (number, 16)]);
        for (i, &(number, place)) in references.iter().enumerate() {
            s.parts(0xc0 + i * 16, &[(place as u32, 7), (place as u32, 5), (3, 2), (0, 3), (3, 4), (3, 4)]);
            s.u32(0xc0 + i * 16 + 12, number);
        }
        let mut stream = console::join(slices.iter().copied());
        stream.extend([0, 0, 1, 0x0b, 0, 0, 1, 0x0b]);
        s.u32(0x48, stream.len() as u32);
        s.u32(0x4c, slices.len() as u32);
        let surfaces: Vec<_> = (0..PLACES).map(|i| (i, i)).collect();
        console.decode(3, &s, &stream, &[], &surfaces);

        let want = direct.decode(picture).unwrap().unwrap();
        let strides = [want.width, want.width / 2, want.width / 2];
        console.check(current, [&want.y, &want.u, &want.v], strides, &format!("picture {index}"));
        checked += 1;
        if is_reference {
            references.push((number, current));
            if references.len() > sps.max_num_ref_frames.max(1) as usize {
                references.remove(0);
            }
        }
    }
    assert!(checked >= least, "{checked}");
}

#[test]
fn every_picture_is_right() {
    check(include_bytes!("films/small.h264"), 21);
}
