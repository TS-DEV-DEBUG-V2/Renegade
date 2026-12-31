// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/h265/headers.rs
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

//! The headers of an H.265 film, from the values that the console has.

use crate::bits::Bits;
use crate::fields::Fields;
use crate::load;
use crate::nvdec::Work;

use super::scaling::Tables;

/// Bits for the place of a picture in the order. More than any film has, so that nothing ever wraps around too early.
const ORDER_BITS: u32 = 16;

/// Columns and rows that are decoded on their own, in units of the largest blocks.
#[derive(Default)]
pub struct Tiles {
    columns: Vec<u32>,
    rows: Vec<u32>,
}

struct Blocks {
    smallest: u32,
    largest: u32,
}

fn blocks(fields: &Fields) -> Blocks {
    let mut parts = fields.parts(0x5c);
    parts.next(12);
    Blocks { smallest: parts.next(4), largest: parts.next(4) }
}

/// The sizes of the tiles are in a table: the width and height of each, row after row.
pub fn tiles(work: &Work, fields: &Fields, register: u32) -> Tiles {
    let mut parts = fields.parts(0x6c);
    parts.next(4);
    if !parts.flag() {
        return Tiles::default();
    }
    parts.next(1);
    let (columns, rows) = (parts.next(5) as usize, parts.next(5) as usize);
    let table = load(work.memory, work.registers.address(register), 32 * 32 * 4).unwrap_or_default();
    let table = Fields(&table);
    let size = |i: usize, is_height: usize| table.u16((i * 2 + is_height) * 2) as u32;
    let (columns, rows) = (columns.max(1), rows.max(1));
    Tiles { columns: (0..columns).map(|i| size(i, 0)).collect(), rows: (0..rows).map(|i| size(i * columns, 1)).collect() }
}

pub fn write(fields: &Fields, number: u32, scaling: Option<&Tables>, tiles: &Tiles) -> Result<Vec<u8>, String> {
    let blocks = blocks(fields);
    // Numbers that make no sense would lead to headers that cannot be written.
    if !(3..=6).contains(&blocks.smallest) || !(blocks.smallest..=6).contains(&blocks.largest) || number > 63 {
        return Err(format!("H.265 with blocks of {} to {} bits", blocks.smallest, blocks.largest));
    }
    let mut stream = Vec::new();
    sequence(fields, &blocks, scaling.is_some(), &mut stream);
    picture(fields, number, scaling, tiles, &mut stream);
    Ok(stream)
}

fn sequence(fields: &Fields, blocks: &Blocks, has_scaling: bool, stream: &mut Vec<u8>) {
    const LEVEL: u32 = 186;
    /// All references are listed for each picture.
    const KEPT: u32 = 15;
    let mut a = fields.parts(0x5c);
    let (chroma_format, luma_bits, chroma_bits) = (a.next(4), a.next(4).max(8), a.next(4).max(8));
    a.next(8);
    let (smallest_transform, largest_transform) = (a.next(4), a.next(4));
    let mut b = fields.parts(0x60);
    let (depth_inter, depth_intra) = (b.next(3), b.next(3));
    let _has_scaling = b.flag();
    let (has_uneven, has_offsets, has_raw) = (b.flag(), b.flag(), b.flag());
    let (raw_luma, raw_chroma, smallest_raw, largest_raw) = (b.next(4), b.next(4), b.next(4), b.next(4));
    let (raw_is_unfiltered, has_old_vectors, is_smooth) = (b.flag(), b.flag(), b.flag());

    let mut bits = Bits::default();
    // Which film it is, one layer, and nothing to leave out.
    bits.put(0, 7);
    bits.flag(true);
    let profile = if luma_bits > 8 { 2 } else { 1 };
    bits.put(profile, 8);
    bits.put(1 << (31 - profile), 32);
    bits.put(0b1001, 4);
    bits.put(0, 32);
    bits.put(0, 12);
    bits.put(LEVEL, 8);
    bits.ue(0);
    bits.ue(chroma_format);
    bits.ue(fields.u16(0x58) as u32);
    bits.ue(fields.u16(0x5a) as u32);
    bits.flag(false);
    bits.ue(luma_bits - 8);
    bits.ue(chroma_bits - 8);
    bits.ue(ORDER_BITS - 4);
    bits.flag(true);
    bits.ue(KEPT);
    bits.ue(0);
    bits.ue(0);
    bits.ue(blocks.smallest - 3);
    bits.ue(blocks.largest - blocks.smallest);
    bits.ue(smallest_transform.saturating_sub(2));
    bits.ue(largest_transform.saturating_sub(smallest_transform));
    bits.ue(depth_inter);
    bits.ue(depth_intra);
    bits.flag(has_scaling);
    if has_scaling {
        // The tables themselves are in the headers of the picture.
        bits.flag(false);
    }
    bits.flag(has_uneven);
    bits.flag(has_offsets);
    bits.flag(has_raw);
    if has_raw {
        bits.put(raw_luma.saturating_sub(1), 4);
        bits.put(raw_chroma.saturating_sub(1), 4);
        bits.ue(smallest_raw.saturating_sub(3));
        bits.ue(largest_raw.saturating_sub(smallest_raw));
        bits.flag(raw_is_unfiltered);
    }
    // References are given in another way.
    bits.ue(0);
    bits.flag(false);
    bits.flag(has_old_vectors);
    bits.flag(is_smooth);
    bits.put(0, 2);
    bits.finish(&[0x42, 1], stream);
}

fn picture(fields: &Fields, number: u32, scaling: Option<&Tables>, tiles: &Tiles, stream: &mut Vec<u8>) {
    let luma_bits = (fields.u32(0x5c) >> 4 & 15).max(8);
    let mut a = fields.parts(0x64);
    let (has_dependent, has_output, extra) = (a.flag(), a.flag(), a.next(3));
    let (hides_signs, has_start) = (a.flag(), a.flag());
    let references = [a.next(4), a.next(4)];
    let quantizer = a.next(7) as i32 - 26 - 6 * (luma_bits as i32 - 8);
    let (is_intra_alone, skips_transform, has_differences, depth) = (a.flag(), a.flag(), a.flag(), a.next(2));
    let mut b = fields.parts(0x6c);
    let (has_chroma, has_weights, has_both_weights, has_bypass) = (b.flag(), b.flag(), b.flag(), b.flag());
    let (has_tiles, is_parallel) = (b.flag(), b.flag());
    b.next(10);
    let (over_tiles, over_slices) = (b.flag(), b.flag());
    let (has_filter, is_filter_changed, is_filter_off) = (b.flag(), b.flag(), b.flag());
    let (is_reordered, merge, has_extension) = (b.flag(), b.next(3), b.flag());

    let mut bits = Bits::default();
    bits.ue(number);
    bits.ue(0);
    bits.flag(has_dependent);
    bits.flag(has_output);
    bits.put(extra, 3);
    bits.flag(hides_signs);
    bits.flag(has_start);
    references.iter().for_each(|r| bits.ue(r.saturating_sub(1)));
    bits.se(quantizer);
    bits.flag(is_intra_alone);
    bits.flag(skips_transform);
    bits.flag(has_differences);
    if has_differences {
        bits.ue(depth);
    }
    bits.se(fields.i8(0x68) as i32);
    bits.se(fields.i8(0x69) as i32);
    bits.flag(has_chroma);
    bits.flag(has_weights);
    bits.flag(has_both_weights);
    bits.flag(has_bypass);
    bits.flag(has_tiles);
    bits.flag(is_parallel);
    if has_tiles {
        bits.ue(tiles.columns.len() as u32 - 1);
        bits.ue(tiles.rows.len() as u32 - 1);
        bits.flag(false);
        // The last ones get what is left.
        for sizes in [&tiles.columns, &tiles.rows] {
            sizes[..sizes.len() - 1].iter().for_each(|s| bits.ue(s.saturating_sub(1)));
        }
        bits.flag(over_tiles);
    }
    bits.flag(over_slices);
    bits.flag(has_filter);
    if has_filter {
        bits.flag(is_filter_changed);
        bits.flag(is_filter_off);
        if !is_filter_off {
            bits.se(fields.i8(0x6a) as i32 / 2);
            bits.se(fields.i8(0x6b) as i32 / 2);
        }
    }
    bits.flag(scaling.is_some());
    if let Some(tables) = scaling {
        tables.write(&mut bits);
    }
    bits.flag(is_reordered);
    bits.ue(merge.saturating_sub(2));
    bits.flag(has_extension);
    bits.flag(false);
    bits.finish(&[0x44, 1], stream);
}
