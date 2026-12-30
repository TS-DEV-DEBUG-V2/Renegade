// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/tiling.rs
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

//! The block-linear memory layout: blocks of GOBs, each 64 bytes wide and 8 lines high.

use std::ops::Range;

const GOB_WIDTH: usize = 64;
const GOB_HEIGHT: usize = 8;
const GOB_SIZE: usize = GOB_WIDTH * GOB_HEIGHT;
/// The bytes that are always next to each other.
const RUN: usize = 16;

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    /// Bytes in a line.
    width: usize,
    height: usize,
    depth: usize,
    block_height_log2: u32,
    block_depth_log2: u32,
}

impl Layout {
    /// `None` if the sizes are not ones the GPU has.
    pub fn new(width: usize, height: usize, depth: usize, block_height_log2: u32, block_depth_log2: u32) -> Option<Layout> {
        let sizes = (1..=1 << 19).contains(&width) && (1..=1 << 16).contains(&height) && (1..=1 << 14).contains(&depth);
        let blocks = block_height_log2 <= 5 && block_depth_log2 <= 5;
        (sizes && blocks).then_some(Layout { width, height, depth, block_height_log2, block_depth_log2 })
    }

    fn block_lines(&self) -> usize {
        GOB_HEIGHT << self.block_height_log2
    }

    fn block_size(&self) -> usize {
        GOB_SIZE << self.block_height_log2 << self.block_depth_log2
    }

    /// Bytes in a row of blocks.
    fn row_size(&self) -> usize {
        self.width.div_ceil(GOB_WIDTH) * self.block_size()
    }

    /// Where the row of blocks with line `y` starts.
    fn row(&self, y: usize, z: usize) -> usize {
        let rows_per_slab = self.height.div_ceil(self.block_lines());
        ((z >> self.block_depth_log2) * rows_per_slab + y / self.block_lines()) * self.row_size()
    }

    /// Where slice `z` starts. Those of a block follow each other, and are not whole on their own.
    pub fn slice(&self, z: usize) -> usize {
        self.row(0, z) + ((z & ((1 << self.block_depth_log2) - 1)) << self.block_height_log2) * GOB_SIZE
    }

    pub fn size(&self) -> usize {
        self.row(self.height - 1, self.depth - 1) + self.row_size()
    }

    /// The bytes that hold some lines of a slice, and maybe others. `None` if there are no such lines.
    pub fn lines(&self, y: Range<usize>, z: usize) -> Option<Range<usize>> {
        let inside = !y.is_empty() && y.end <= self.height && z < self.depth;
        inside.then(|| self.row(y.start, z)..self.row(y.end - 1, z) + self.row_size())
    }

    /// Copies part of a line out of a surface, whose bytes from `start` are in `tiled`. What is not there is left alone.
    pub fn read_line(&self, tiled: &[u8], start: usize, x: usize, y: usize, z: usize, out: &mut [u8]) {
        self.pieces(x..x + out.len(), y, z, |from, to, len| {
            let from = from - start;
            // Copies of a fixed length need no call.
            if len == RUN {
                if let Some(source) = tiled.get(from..from + RUN) {
                    out[to..to + RUN].copy_from_slice(source);
                }
            } else if let Some(source) = tiled.get(from..from + len) {
                out[to..to + len].copy_from_slice(source);
            }
        });
    }

    /// The opposite of `read_line`.
    pub fn write_line(&self, tiled: &mut [u8], start: usize, x: usize, y: usize, z: usize, line: &[u8]) {
        self.pieces(x..x + line.len(), y, z, |to, from, len| {
            let to = to - start;
            if len == RUN {
                if let Some(target) = tiled.get_mut(to..to + RUN) {
                    target.copy_from_slice(&line[from..from + RUN]);
                }
            } else if let Some(target) = tiled.get_mut(to..to + len) {
                target.copy_from_slice(&line[from..from + len]);
            }
        });
    }

    /// Splits part of a line into pieces that are contiguous in memory. Gives `each` where a piece is, counted from
    /// the start of the surface, where in the part it is, and its length.
    #[inline]
    pub fn pieces(&self, x: Range<usize>, y: usize, z: usize, mut each: impl FnMut(usize, usize, usize)) {
        let gob_in_block = ((z & ((1 << self.block_depth_log2) - 1)) << self.block_height_log2)
            + y % self.block_lines() / GOB_HEIGHT;
        let line = self.row(y, z) + gob_in_block * GOB_SIZE + ((y & 6) << 5 | (y & 1) << 4);
        let block = self.block_size();
        let mut at = x.start;
        while at < x.end {
            let end = ((at / RUN + 1) * RUN).min(x.end);
            let from = line + at / GOB_WIDTH * block + ((at & 0x20) << 3 | (at & 0x10) << 1 | at & 15);
            each(from, at - x.start, end - at);
            at = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_offsets() {
        // Two GOBs wide, blocks two GOBs high and two slices deep.
        let layout = Layout::new(128, 32, 4, 1, 1).unwrap();
        for ((x, y, z), expected) in [
            ((0, 0, 0), 0),
            ((0, 1, 0), 0x10),
            ((16, 0, 0), 0x20),
            ((0, 2, 0), 0x40),
            ((32, 0, 0), 0x100),
            ((63, 7, 0), 0x1ff),
            ((0, 8, 0), 0x200),
            ((0, 0, 1), 0x400),
            ((64, 0, 0), 0x800),
            ((0, 16, 0), 0x1000),
            ((0, 0, 2), 0x2000),
        ] {
            let mut found = None;
            layout.pieces(x..x + 1, y, z, |at, _, _| found = Some(at));
            assert_eq!(found, Some(expected), "{x} {y} {z}");
        }
        assert_eq!(layout.size(), 0x4000);
        assert_eq!([0, 1, 2, 3].map(|z| layout.slice(z)), [0, 0x400, 0x2000, 0x2400]);
    }

    #[test]
    fn every_byte_has_its_own_place() {
        let layout = Layout::new(192, 40, 3, 1, 1).unwrap();
        let mut seen = vec![false; layout.size()];
        for z in 0..3 {
            for y in 0..40 {
                let range = layout.lines(y..y + 1, z).unwrap();
                layout.pieces(0..192, y, z, |at, _, len| {
                    assert!(range.start <= at && at + len <= range.end);
                    for byte in &mut seen[at..at + len] {
                        assert!(!std::mem::replace(byte, true));
                    }
                });
            }
        }
        assert_eq!(seen.iter().filter(|&&s| s).count(), 192 * 40 * 3);
    }
}
