// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/h264/headers.rs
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

//! The headers of an H.264 film, from the values that the console has.

use crate::bits::Bits;
use crate::fields::{Fields, Parts};

/// The order in which the entries of a table are written, by their places from left to right and top to bottom.
const ZIGZAG_4: [u8; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const ZIGZAG_8: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55,
    62, 63,
];
/// What tables have if they change nothing.
const FLAT: u8 = 16;
const REFERENCES: usize = 0xc0;
const TABLES_4: usize = 0x1c0;
const TABLES_8: usize = 0x220;

pub struct Values<'a> {
    fields: &'a Fields<'a>,
    frames_only: bool,
    is_mixed: bool,
    has_direct_8x8: bool,
    has_weights: bool,
    is_intra_alone: bool,
    is_field: bool,
    pub is_second_field: bool,
    frame_bits: u32,
    order_type: u32,
    quantizer: i32,
    chroma: [i32; 2],
    has_both_weights: u32,
    /// Which picture this one becomes.
    pub current: usize,
    pub pitch: usize,
}

impl<'a> Values<'a> {
    pub fn read(fields: &'a Fields<'a>) -> Values<'a> {
        let mut a: Parts = fields.parts(0xb0);
        let is_mixed = a.flag();
        let has_direct_8x8 = a.flag();
        let has_weights = a.flag();
        let is_intra_alone = a.flag();
        let _is_reference = a.flag();
        let is_field = a.flag();
        let _is_bottom = a.flag();
        let is_second_field = a.flag();
        let frame_bits = a.next(4);
        let _chroma_format = a.next(2);
        let order_type = a.next(2);
        let quantizer = a.signed(6);
        let chroma = [a.signed(5), a.signed(5)];
        let mut b = fields.parts(0xb4);
        Values {
            fields,
            frames_only: fields.u32(0x60) != 0,
            is_mixed,
            has_direct_8x8,
            has_weights,
            is_intra_alone,
            is_field,
            is_second_field,
            frame_bits,
            order_type,
            quantizer,
            chroma,
            has_both_weights: b.next(2),
            current: b.next(7) as usize,
            pitch: fields.u32(0x8c) as usize,
        }
    }

    /// The pictures that this one can refer to: their numbers, and whether they stay for longer.
    pub fn references(&self) -> Vec<(u32, bool)> {
        let entry = |i: usize| {
            let at = REFERENCES + i * 16;
            let mut parts = self.fields.parts(at);
            let (_place, state) = (parts.next(12), parts.next(2));
            let (is_long, is_missing) = (parts.flag(), parts.flag());
            (state != 0 && !is_missing).then(|| (self.fields.u32(at + 12), is_long))
        };
        (0..16).filter_map(entry).collect()
    }

    /// What every sequence starts with, and what every picture can have for itself.
    pub fn write(&self, number: u32) -> Vec<u8> {
        let mut stream = Vec::new();
        self.sequence(&mut stream);
        self.picture(number, &mut stream);
        stream
    }

    fn sequence(&self, stream: &mut Vec<u8>) {
        const HIGH: u32 = 100;
        const LEVEL: u32 = 52;
        const HALF_COLORS: u32 = 1;
        /// The console says which ones are gone, so none ever has to go because there are too many.
        const REFERENCES: u32 = 16;
        let value = |at| self.fields.u32(at);
        let mut bits = Bits::default();
        bits.put(HIGH, 8);
        bits.put(0, 8);
        bits.put(LEVEL, 8);
        bits.ue(0);
        bits.ue(HALF_COLORS);
        // 8 bits for both, no way around the transform, and no tables here.
        bits.ue(0);
        bits.ue(0);
        bits.put(0, 2);
        bits.ue(self.frame_bits);
        bits.ue(self.order_type);
        match self.order_type {
            0 => bits.ue(value(0x58)),
            1 => {
                bits.flag(value(0x5c) != 0);
                bits.se(0);
                bits.se(0);
                bits.ue(0);
            }
            _ => {}
        }
        bits.ue(REFERENCES);
        bits.flag(false);
        bits.ue(value(0x64).saturating_sub(1));
        let rows = value(0x68) / if self.frames_only { 1 } else { 2 };
        bits.ue(rows.saturating_sub(1));
        bits.flag(self.frames_only);
        if !self.frames_only {
            // A field does not say how frames are. Nothing in it depends on that.
            bits.flag(self.is_mixed || self.is_field);
        }
        bits.flag(self.has_direct_8x8);
        // Nothing is cut off, and nothing said about how to show it.
        bits.put(0, 2);
        bits.finish(&[0x67], stream);
    }

    fn picture(&self, number: u32, stream: &mut Vec<u8>) {
        let value = |at| self.fields.u32(at);
        let has_8x8 = value(0x88) != 0;
        let mut bits = Bits::default();
        bits.ue(number);
        bits.ue(0);
        bits.flag(value(0x70) != 0);
        bits.flag(value(0x74) != 0);
        bits.ue(0);
        bits.ue(value(0x78));
        bits.ue(value(0x7c));
        bits.flag(self.has_weights);
        bits.put(self.has_both_weights, 2);
        bits.se(self.quantizer);
        bits.se(0);
        bits.se(self.chroma[0]);
        bits.flag(value(0x80) != 0);
        bits.flag(self.is_intra_alone);
        bits.flag(value(0x84) != 0);
        bits.flag(has_8x8);
        let tables = self.fields.0.get(TABLES_4..TABLES_8 + 2 * 64).unwrap_or_default();
        // Programs that have none may also leave them empty.
        let has_tables = tables.iter().any(|&v| v != FLAT) && tables.iter().any(|&v| v != 0);
        bits.flag(has_tables);
        if has_tables {
            (0..6).for_each(|i| table(&mut bits, &self.fields.array(TABLES_4 + i * 16), &ZIGZAG_4));
            if has_8x8 {
                (0..2).for_each(|i| table(&mut bits, &self.fields.array(TABLES_8 + i * 64), &ZIGZAG_8));
            }
        }
        bits.se(self.chroma[1]);
        bits.finish(&[0x68], stream);
    }
}

/// Each entry is written as the difference to the one before.
fn table<const N: usize>(bits: &mut Bits, table: &[u8; N], order: &[u8; N]) {
    bits.flag(true);
    let mut last = 8;
    for &place in order {
        // Zero would mean that the rest is missing.
        let entry = table[place as usize].max(1);
        bits.se(entry.wrapping_sub(last) as i8 as i32);
        last = entry;
    }
}

#[test]
fn orders_have_every_place_once() {
    let mut all = ZIGZAG_8;
    all.sort();
    assert!(all.iter().enumerate().all(|(i, &v)| i == v as usize));
    let mut all = ZIGZAG_4;
    all.sort();
    assert!(all.iter().enumerate().all(|(i, &v)| i == v as usize));
}
