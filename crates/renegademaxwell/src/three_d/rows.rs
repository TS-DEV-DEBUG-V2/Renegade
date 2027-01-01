// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/rows.rs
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

//! What is new for each instance. That is only a few bytes each time, and there are many instances.

use super::*;

/// These attributes of one instance, 4 words for each.
pub(super) fn row(r: &Registers, host: &dyn Host, attributes: &[u32], [instance, first]: [u32; 2]) -> Result<Vec<u8>, String> {
    let mut out = vec![0; attributes.len() * 16];
    for (out, &attribute) in out.chunks_exact_mut(16).zip(attributes) {
        let a = r[0x458 + attribute as usize];
        let (buffer, offset) = ((a & 0x1f) as usize, (a >> 7 & 0x3fff) as u64);
        let array = &r[0x700 + buffer * 4..];
        if array[0] >> 12 & 1 == 0 || a >> 6 & 1 != 0 || a >> 21 & 0x3f == 0 {
            put_words(out, [0, 0, 0, 1f32.to_bits()]);
            continue;
        }
        let layout = VertexFormat::new(a >> 21 & 0x3f, a >> 27 & 7)
            .ok_or_else(|| format!("a vertex format ({:#x}, {})", a >> 21 & 0x3f, a >> 27 & 7))?;
        let default = [0, 0, 0, if layout.is_integer() { 1 } else { 1f32.to_bits() }];
        let number = first.wrapping_add(instance.checked_div(array[3]).unwrap_or(0));
        let start = address(array, 1) + number as u64 * (array[0] & 0xfff) as u64 + offset;
        // The limit is the last byte, and what is not all before it is not there.
        let end = address(r, 0x7c0 + buffer * 2) + 1;
        let mut bytes = [0; 16];
        let size = layout.size();
        let is_there = start + size as u64 <= end && host.read(start, &mut bytes[..size]);
        put_words(out, if is_there { layout.unpack(&bytes[..size], a >> 31 != 0, default) } else { default });
    }
    Ok(out)
}

/// The same for several instances, one after the other.
pub(super) fn rows(r: &Registers, host: &dyn Host, attributes: &[u32], numbers: Range<u32>, first: u32) -> Result<Vec<u8>, String> {
    let (count, width) = (numbers.len(), attributes.len() * 16);
    let mut out = vec![0; count * width];
    let mut bytes = Vec::new();
    for (slot, &attribute) in attributes.iter().enumerate() {
        let a = r[0x458 + attribute as usize];
        let (buffer, offset) = ((a & 0x1f) as usize, (a >> 7 & 0x3fff) as u64);
        let array = &r[0x700 + buffer * 4..];
        let (stride, size) = ((array[0] & 0xfff) as usize, VertexFormat::new(a >> 21 & 0x3f, a >> 27 & 7).map(|l| l.size()));
        let start = address(array, 1) + first.wrapping_add(numbers.start) as u64 * stride as u64 + offset;
        let end = address(r, 0x7c0 + buffer * 2) + 1;
        // All are there, one after the other, and as the host wants them.
        let is_simple = array[0] >> 12 & 1 != 0 && a >> 6 & 1 == 0 && a >> 31 == 0 && array[3] == 1 && a >> 21 & 0x3f == 1;
        let size = size.filter(|_| is_simple && count != 0 && a >> 27 & 7 == 7 && first.checked_add(numbers.end).is_some());
        if let Some(size) = size {
            bytes.resize(stride * (count - 1) + size, 0);
            if start + bytes.len() as u64 <= end && host.read(start, &mut bytes) {
                for (i, out) in out.chunks_exact_mut(width).enumerate() {
                    out[slot * 16..][..size].copy_from_slice(&bytes[i * stride..][..size]);
                }
                continue;
            }
        }
        for (number, out) in numbers.clone().zip(out.chunks_exact_mut(width)) {
            out[slot * 16..][..16].copy_from_slice(&row(r, host, &[attribute], [number, first])?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memory(Vec<u8>);

    impl Host for Memory {
        fn read(&self, at: u64, out: &mut [u8]) -> bool {
            let from = self.0.get(at as usize..at as usize + out.len());
            from.map(|from| out.copy_from_slice(from)).is_some()
        }

        fn write(&mut self, _: u64, _: &[u8]) -> bool {
            false
        }

        fn increment_syncpoint(&mut self, _: u32) {}

        fn time(&self) -> u64 {
            0
        }
    }

    #[test]
    fn is_what_reading_all_gives() {
        let host = Memory((0..0x2000).map(|i| (i * 7 ^ i >> 3) as u8).collect());
        let mut r: Box<Registers> = vec![0; 0x2000].into_boxed_slice();
        // Two buffers: a new part for each instance, and one for every two.
        for (i, (at, stride, every, size)) in [(0x100, 24, 1, 0x80), (0x800, 16, 2, 0x31)].into_iter().enumerate() {
            (r[0x700 + i * 4], r[0x702 + i * 4], r[0x703 + i * 4], r[0x620 + i]) = (1 << 12 | stride, at, every, 1);
            r[0x7c1 + i * 2] = at + size;
        }
        let formats = [0x02 << 21 | 7 << 27, 1 | 0x0a << 21 | 2 << 27 | 1 << 31, 1 | 4 << 7 | 0x0f << 21 | 4 << 27, 1 << 6];
        formats.iter().enumerate().for_each(|(i, &f)| r[0x458 + i] = f);
        let attributes = [0, 1, 2, 3, 4];
        for instance in 0..8 {
            for first in [0, 1] {
                let numbers = [instance, first];
                let (one, all) = (row(&r, &host, &attributes, numbers), fetch(&r, &host, &attributes, 0..1, numbers));
                assert_eq!(one.unwrap(), all.unwrap(), "{numbers:?}");
            }
        }
        // Also if they are four whole numbers, and up to where there are no more.
        r[0x45c] = 2 | 1 << 21 | 7 << 27;
        (r[0x708], r[0x70a], r[0x70b], r[0x622], r[0x7c5]) = (1 << 12 | 20, 0x1000, 1, 1, 0x1000 + 90);
        for range in [0..3, 1..4, 2..8, 5..5] {
            let one_by_one: Vec<u8> = range.clone().flat_map(|i| row(&r, &host, &attributes, [i, 1]).unwrap()).collect();
            assert_eq!(rows(&r, &host, &attributes, range.clone(), 1).unwrap(), one_by_one, "{range:?}");
        }
    }
}
