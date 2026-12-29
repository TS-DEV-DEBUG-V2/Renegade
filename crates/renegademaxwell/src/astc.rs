// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/astc.rs
//   Part of: renegademaxwell - the guest's GPU: command engines, textures and shader translation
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

//! Decodes ASTC textures with 8 bits per component, which desktop GPUs cannot read. Follows the Khronos data format
//! specification. Blocks that are not valid, and those with high dynamic range, become magenta.

const BLOCK: usize = 16;
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
type Color = [i32; 4];

/// How many values a number can have: 3 or 5 times or just a power of 2.
#[derive(Clone, Copy)]
struct Range {
    trits: bool,
    quints: bool,
    bits: u32,
}

const fn range(trits: bool, quints: bool, bits: u32) -> Range {
    Range { trits, quints, bits }
}

/// From 2 values to 256.
const RANGES: [Range; 21] = {
    const T: bool = true;
    const F: bool = false;
    [
        range(F, F, 1), range(T, F, 0), range(F, F, 2), range(F, T, 0), range(T, F, 1), range(F, F, 3), range(F, T, 1),
        range(T, F, 2), range(F, F, 4), range(F, T, 2), range(T, F, 3), range(F, F, 5), range(F, T, 3), range(T, F, 4),
        range(F, F, 6), range(F, T, 4), range(T, F, 5), range(F, F, 7), range(F, T, 5), range(T, F, 6), range(F, F, 8),
    ]
};
/// Colors have at least 6 values.
const FIRST_COLOR_RANGE: usize = 4;

impl Range {
    /// Bits that some numbers take.
    fn size(self, count: usize) -> usize {
        let extra = if self.trits {
            (count * 8).div_ceil(5)
        } else if self.quints {
            (count * 7).div_ceil(3)
        } else {
            0
        };
        extra + count * self.bits as usize
    }

    /// Reads numbers as pairs of their trit or quint and their bits.
    fn read(self, data: u128, count: usize) -> Vec<(u32, u32)> {
        let size = self.size(count);
        let data = if size < 128 { data & ((1 << size) - 1) } else { data };
        let mut at = 0;
        let mut take = |bits: u32| {
            let v = if at < 128 { (data >> at) as u32 & ((1 << bits) - 1) } else { 0 };
            at += bits;
            v
        };
        let mut out = Vec::with_capacity(count + 4);
        while out.len() < count {
            if self.trits {
                let mut m = [0; 5];
                let mut t = 0;
                for (i, (size, shift)) in [(2, 0), (2, 2), (1, 4), (2, 5), (1, 7)].into_iter().enumerate() {
                    m[i] = take(self.bits);
                    t |= take(size) << shift;
                }
                out.extend(trits(t).into_iter().zip(m));
            } else if self.quints {
                let mut m = [0; 3];
                let mut q = 0;
                for (i, (size, shift)) in [(3, 0), (2, 3), (2, 5)].into_iter().enumerate() {
                    m[i] = take(self.bits);
                    q |= take(size) << shift;
                }
                out.extend(quints(q).into_iter().zip(m));
            } else {
                out.push((0, take(self.bits)));
            }
        }
        out.truncate(count);
        out
    }

    /// Spreads a number over 0 to 255.
    fn color(self, (d, m): (u32, u32)) -> i32 {
        if !self.trits && !self.quints {
            return repeat(m, self.bits, 8) as i32;
        }
        let a = if m & 1 != 0 { 0x1ff } else { 0 };
        let x = m >> 1;
        let (c, b) = match (self.trits, self.bits) {
            (true, 1) => (204, 0),
            (true, 2) => (93, x << 8 | x << 4 | x << 2 | x << 1),
            (true, 3) => (44, x << 7 | x << 2 | x),
            (true, 4) => (22, x << 6 | x),
            (true, 5) => (11, x << 5 | x >> 2),
            (true, _) => (5, x << 4 | x >> 4),
            (false, 1) => (113, 0),
            (false, 2) => (54, x << 8 | x << 3 | x << 2),
            (false, 3) => (26, x << 7 | x << 1 | x >> 1),
            (false, 4) => (13, x << 6 | x >> 1),
            (false, _) => (6, x << 5 | x >> 3),
        };
        let t = (d * c + b) ^ a;
        (a & 0x80 | t >> 2) as i32
    }

    /// Spreads a number over 0 to 64.
    fn weight(self, (d, m): (u32, u32)) -> i32 {
        let v = match (self.trits, self.quints, self.bits) {
            (false, false, bits) => repeat(m, bits, 6),
            (true, _, 0) => [0, 32, 63][d as usize],
            (_, _, 0) => [0, 16, 32, 47, 63][d as usize],
            (trits, _, bits) => {
                let a = if m & 1 != 0 { 0x7f } else { 0 };
                let x = m >> 1;
                let (c, b) = match (trits, bits) {
                    (true, 1) => (50, 0),
                    (true, 2) => (23, x << 6 | x << 2 | x),
                    (true, _) => (11, x << 5 | x),
                    (false, 1) => (28, 0),
                    (false, _) => (13, x << 6 | x << 1),
                };
                let t = (d * c + b) ^ a;
                a & 0x20 | t >> 2
            }
        };
        (if v > 32 { v + 1 } else { v }) as i32
    }
}

/// Repeats the bits of a number until there are enough.
fn repeat(v: u32, bits: u32, wanted: u32) -> u32 {
    let mut out = v;
    let mut have = bits;
    while have < wanted {
        out = out << bits | v;
        have += bits;
    }
    out >> (have - wanted)
}

fn trits(t: u32) -> [u32; 5] {
    let bit = |v: u32, i: u32| v >> i & 1;
    let (c, t3, t4) = if t >> 2 & 7 == 7 {
        (t >> 5 << 2 | t & 3, 2, 2)
    } else if t >> 5 & 3 == 3 {
        (t & 31, bit(t, 7), 2)
    } else {
        (t & 31, t >> 5 & 3, bit(t, 7))
    };
    let (t0, t1, t2) = if c & 3 == 3 {
        (bit(c, 3) << 1 | bit(c, 2) & !bit(c, 3), bit(c, 4), 2)
    } else if c >> 2 & 3 == 3 {
        (c & 3, 2, 2)
    } else {
        (bit(c, 1) << 1 | bit(c, 0) & !bit(c, 1), c >> 2 & 3, bit(c, 4))
    };
    [t0, t1, t2, t3, t4]
}

fn quints(q: u32) -> [u32; 3] {
    if q >> 1 & 3 == 3 && q >> 5 & 3 == 0 {
        let low = q & 1;
        let other = if low != 0 { 0 } else { q >> 3 & 3 };
        // The high bit alone, or the other two.
        return [4, 4, low << 2 | other];
    }
    let (c, q2) = if q >> 1 & 3 == 3 {
        ((q >> 3 & 3) << 3 | (!q >> 5 & 3) << 1 | q & 1, 4)
    } else {
        (q & 31, q >> 5 & 3)
    };
    if c & 7 == 5 { [c >> 3, 4, q2] } else { [c & 7, c >> 3, q2] }
}

/// Which part of a block a pixel belongs to.
fn partition(seed: u32, x: u32, y: u32, count: u32, small: bool) -> usize {
    let (x, y) = if small { (x << 1, y << 1) } else { (x, y) };
    let seed = seed + (count - 1) * 1024;
    let mut r = seed;
    r ^= r >> 15;
    r = r.wrapping_sub(r << 17);
    r = r.wrapping_add(r << 7);
    r = r.wrapping_add(r << 4);
    r ^= r >> 5;
    r = r.wrapping_add(r << 16);
    r ^= r >> 7;
    r ^= r >> 3;
    r ^= r << 6;
    r ^= r >> 17;
    let one = if seed & 2 != 0 { 4 } else { 5 };
    let other = if count == 3 { 6 } else { 5 };
    let shifts = if seed & 1 != 0 { [one, other] } else { [other, one] };
    let s = |i: u32| {
        let v = r >> (i * 4) & 15;
        v * v >> shifts[i as usize % 2]
    };
    let a = (s(0) * x + s(1) * y + (r >> 14)) & 63;
    let b = (s(2) * x + s(3) * y + (r >> 10)) & 63;
    let c = if count > 2 { (s(4) * x + s(5) * y + (r >> 6)) & 63 } else { 0 };
    let d = if count > 3 { (s(6) * x + s(7) * y + (r >> 2)) & 63 } else { 0 };
    if a >= b && a >= c && a >= d {
        0
    } else if b >= c && b >= d {
        1
    } else if c >= d {
        2
    } else {
        3
    }
}

/// The two colors of a partition.
fn endpoints(mode: u32, v: &[i32]) -> Option<(Color, Color)> {
    // Moves a bit from the difference to the base, and gives the difference its sign.
    let difference = |a: i32, b: i32| {
        let (b, a) = (b >> 1 | a & 0x80, a >> 1 & 0x3f);
        (if a & 0x20 != 0 { a - 0x40 } else { a }, b)
    };
    let contract = |[r, g, b, a]: Color| [(r + b) >> 1, (g + b) >> 1, b, a];
    let (first, second) = match mode {
        0 => ([v[0], v[0], v[0], 255], [v[1], v[1], v[1], 255]),
        1 => {
            let low = v[0] >> 2 | v[1] & 0xc0;
            let high = low + (v[1] & 0x3f);
            ([low, low, low, 255], [high, high, high, 255])
        }
        4 => ([v[0], v[0], v[0], v[2]], [v[1], v[1], v[1], v[3]]),
        5 => {
            let ((d, l), (e, a)) = (difference(v[1], v[0]), difference(v[3], v[2]));
            ([l, l, l, a], [l + d, l + d, l + d, a + e])
        }
        6 | 10 => {
            let (a, b) = if mode == 10 { (v[4], v[5]) } else { (255, 255) };
            ([v[0] * v[3] >> 8, v[1] * v[3] >> 8, v[2] * v[3] >> 8, a], [v[0], v[1], v[2], b])
        }
        8 | 12 => {
            let (a, b) = if mode == 12 { (v[6], v[7]) } else { (255, 255) };
            let (x, y) = ([v[0], v[2], v[4], a], [v[1], v[3], v[5], b]);
            if v[1] + v[3] + v[5] >= v[0] + v[2] + v[4] { (x, y) } else { (contract(y), contract(x)) }
        }
        9 | 13 => {
            let parts = [difference(v[1], v[0]), difference(v[3], v[2]), difference(v[5], v[4])];
            let (e, a) = if mode == 13 { difference(v[7], v[6]) } else { (0, 255) };
            let x = [parts[0].1, parts[1].1, parts[2].1, a];
            let y = [x[0] + parts[0].0, x[1] + parts[1].0, x[2] + parts[2].0, a + e];
            if parts.iter().map(|p| p.0).sum::<i32>() >= 0 { (x, y) } else { (contract(y), contract(x)) }
        }
        _ => return None,
    };
    Some((first.map(|c| c.clamp(0, 255)), second.map(|c| c.clamp(0, 255))))
}

/// Decodes one block. `None` if it cannot be.
fn block(data: u128, width: usize, height: usize, srgb: bool, out: &mut [[u8; 4]]) -> Option<()> {
    let bits = |at: usize, count: u32| (data >> at) as u32 & ((1u32 << count) - 1);
    if bits(0, 9) == 0x1fc {
        // The same color everywhere.
        if bits(9, 1) != 0 {
            return None;
        }
        out.fill(std::array::from_fn(|i| bits(64 + i * 16 + 8, 8) as u8));
        return Some(());
    }
    let (a, b) = (bits(5, 2) as usize, bits(7, 2) as usize);
    let (mut dual, mut fine) = (bits(10, 1) != 0, bits(9, 1) != 0);
    let (r, columns, rows) = if bits(0, 2) != 0 {
        let (columns, rows) = match bits(2, 2) {
            0 => (b + 4, a + 2),
            1 => (b + 8, a + 2),
            2 => (a + 2, b + 8),
            _ if b & 2 == 0 => (a + 2, b + 6),
            _ => ((b & 1) + 2, a + 2),
        };
        (bits(4, 1) | bits(0, 2) << 1, columns, rows)
    } else {
        let size = match b {
            0 => (12, a + 2),
            1 => (a + 2, 12),
            2 => {
                (dual, fine) = (false, false);
                (a + 6, bits(9, 2) as usize + 6)
            }
            _ if a == 0 => (6, 10),
            _ if a == 1 => (10, 6),
            _ => return None,
        };
        (bits(4, 1) | bits(2, 2) << 1, size.0, size.1)
    };
    if r < 2 || columns > width || rows > height {
        return None;
    }
    let weights = RANGES[r as usize - 2 + if fine { 6 } else { 0 }];
    let planes = if dual { 2 } else { 1 };
    let count = columns * rows * planes;
    let weight_bits = weights.size(count);
    if count > 64 || !(24..=96).contains(&weight_bits) {
        return None;
    }

    let partitions = bits(11, 2) + 1;
    if partitions == 4 && dual {
        return None;
    }
    let mut below = 128 - weight_bits;
    let mut modes = [0; 4];
    let color_at = if partitions == 1 {
        modes[0] = bits(13, 4);
        17
    } else {
        let class = bits(23, 2);
        if class == 0 {
            modes = [bits(25, 4); 4];
        } else {
            let more = partitions * 3 - 4;
            below -= more as usize;
            let all = bits(25, 4) | bits(below, more) << 4;
            for i in 0..partitions {
                let kind = all >> (partitions + i * 2) & 3;
                modes[i as usize] = (class - 1 + (all >> i & 1)) << 2 | kind;
            }
        }
        29
    };
    let second_plane = if dual {
        below -= 2;
        Some(bits(below, 2) as usize)
    } else {
        None
    };

    let modes = &modes[..partitions as usize];
    let needed = |mode: u32| (mode as usize / 4 + 1) * 2;
    let values: usize = modes.iter().map(|&m| needed(m)).sum();
    if values > 18 {
        return None;
    }
    let room = below.checked_sub(color_at)?;
    let colors = *RANGES[FIRST_COLOR_RANGE..].iter().rev().find(|r| r.size(values) <= room)?;
    let values: Vec<i32> = colors.read(data >> color_at, values).into_iter().map(|v| colors.color(v)).collect();
    let mut from = 0;
    let mut ends = [([0; 4], [0; 4]); 4];
    for (ends, &mode) in ends.iter_mut().zip(modes) {
        *ends = endpoints(mode, &values[from..from + needed(mode)])?;
        from += needed(mode);
    }

    // Weights are stored backwards from the end.
    let grid: Vec<i32> = weights.read(data.reverse_bits(), count).into_iter().map(|v| weights.weight(v)).collect();
    let scale = |size: usize| (1024 + size / 2) / (size - 1);
    let (scale_x, scale_y) = (scale(width), scale(height));
    let at = |column: usize, row: usize, plane: usize| {
        // Places at the edge have no share in what is past it.
        grid.get((row * columns + column) * planes + plane).copied().unwrap_or(0)
    };
    for y in 0..height {
        for x in 0..width {
            let place = |scale: usize, v: usize, size: usize| (scale * v * (size - 1) + 32) >> 6;
            let (gx, gy) = (place(scale_x, x, columns), place(scale_y, y, rows));
            let (column, row, fx, fy) = (gx >> 4, gy >> 4, gx as i32 & 15, gy as i32 & 15);
            let both = (fx * fy + 8) >> 4;
            let weight = |plane| {
                (at(column, row, plane) * (16 - fx - fy + both)
                    + at(column + 1, row, plane) * (fx - both)
                    + at(column, row + 1, plane) * (fy - both)
                    + at(column + 1, row + 1, plane) * both
                    + 8)
                    >> 4
            };
            let part = match partitions {
                1 => 0,
                n => partition(bits(13, 10), x as u32, y as u32, n, width * height < 31),
            };
            let (first, second) = ends[part];
            let (one, two) = (weight(0), if dual { weight(1) } else { 0 });
            out[y * width + x] = std::array::from_fn(|c| {
                let w = if second_plane == Some(c) { two } else { one };
                let wide = |v: i32| v << 8 | if srgb { 0x80 } else { v };
                ((wide(first[c]) * (64 - w) + wide(second[c]) * w + 32) >> 14) as u8
            });
        }
    }
    Some(())
}

/// Decodes blocks that follow each other in rows, to 4 bytes for each pixel.
pub fn decode(data: &[u8], width: usize, height: usize, (block_width, block_height): (usize, usize), srgb: bool) -> Vec<u8> {
    let mut out = vec![0; width * height * 4];
    let columns = width.div_ceil(block_width);
    let mut pixels = vec![MAGENTA; block_width * block_height];
    for (i, bytes) in data.chunks_exact(BLOCK).enumerate() {
        let (left, top) = (i % columns * block_width, i / columns * block_height);
        if top >= height {
            break;
        }
        if block(u128::from_le_bytes(bytes.try_into().unwrap()), block_width, block_height, srgb, &mut pixels).is_none() {
            pixels.fill(MAGENTA);
        }
        let shown = block_width.min(width - left);
        for (y, line) in pixels.chunks_exact(block_width).enumerate().take(height - top) {
            let to = ((top + y) * width + left) * 4;
            out[to..to + shown * 4].copy_from_slice(line[..shown].as_flattened());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_digits_take_all_values() {
        // Every group of digits has a code, and no digit is ever too large.
        let all: std::collections::HashSet<_> = (0..256).map(trits).collect();
        assert_eq!(all.len(), 243);
        assert!(all.iter().flatten().all(|&t| t < 3));
        let all: std::collections::HashSet<_> = (0..128).map(quints).collect();
        assert_eq!(all.len(), 125);
        assert!(all.iter().flatten().all(|&q| q < 5));
    }

    #[test]
    fn numbers_spread_over_their_whole_range() {
        for (i, r) in RANGES.iter().enumerate() {
            let digits = if r.trits { 3 } else if r.quints { 5 } else { 1 };
            let all = || (0..digits).flat_map(|d| (0..1 << r.bits).map(move |m| (d, m)));
            let check = |mut v: Vec<i32>, most: i32| {
                v.sort();
                assert_eq!((v[0], v[v.len() - 1]), (0, most), "range {i}");
                assert!(v.windows(2).all(|w| w[0] < w[1]), "range {i}");
                assert!(v.iter().zip(v.iter().rev()).all(|(a, b)| a + b == most), "range {i}");
            };
            if i >= FIRST_COLOR_RANGE {
                check(all().map(|v| r.color(v)).collect(), 255);
            }
            if i < 12 {
                check(all().map(|v| r.weight(v)).collect(), 64);
            }
        }
    }

    #[test]
    fn blocks_of_one_color_and_gradients() {
        let flat: u128 = 0x1fc | 0xffff << 64 | 0x8000 << 80 | 0xffff << 112;
        assert_eq!(decode(&flat.to_le_bytes(), 2, 1, (4, 4), false), [255, 128, 0, 255, 255, 128, 0, 255]);
        // 4 by 4 weights with 2 bits each, from gray 0 to 255 with 8 bits each. The weights go up by one with x.
        let row = 0b00_10_01_11u128;
        let weights = (row << 24 | row << 16 | row << 8 | row) << 96;
        let mode = 0b10 | 0b10 << 5;
        let gradient = mode | 0xff << 25 | weights;
        let out = decode(&gradient.to_le_bytes(), 4, 4, (4, 4), false);
        assert_eq!(out.chunks(4).map(|p| p[0]).collect::<Vec<_>>(), [0, 84, 171, 255].repeat(4));
    }
}
