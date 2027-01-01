// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/points.rs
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

//! Vertices that a shader made and that never were in guest memory, see `shader::points`.

use super::*;
use shader::Point;

/// Attributes that the renderer has, with the buffer of each and the word where the first vertex starts.
pub(super) struct Points {
    pub all: Vec<Point>,
    pub places: Vec<(Storage, u32)>,
    /// How many instances can be read from there.
    pub most: u32,
}

impl Default for Points {
    fn default() -> Points {
        Points { all: Vec::new(), places: Vec::new(), most: u32::MAX }
    }
}

impl Points {
    /// Adds them after everything else that a program reads.
    pub fn add(&self, storage: &mut Vec<Storage>, setup: &mut Vec<u8>) {
        for (buffer, first) in &self.places {
            storage.push(buffer.clone());
            [*first, 0, 0, 0].iter().for_each(|v| setup.extend_from_slice(&v.to_le_bytes()));
        }
    }

    /// The attributes that are not among them.
    pub fn others(&self, attributes: &[u32]) -> Vec<u32> {
        attributes.iter().copied().filter(|a| self.all.iter().all(|p| p.attribute != *a)).collect()
    }
}

/// An attribute that the renderer has: its buffer, the word where it starts, and how many instances are in there.
type There = (Point, Storage, u32, u32);

/// The start and end of a vertex buffer.
fn extent(r: &Registers, buffer: usize) -> (u64, u64) {
    (address(r, 0x701 + buffer * 4), address(r, 0x7c0 + buffer * 2) + 1)
}

/// Where an attribute comes from: its buffer, and whether it is new for each instance. `None` if it is constant.
fn stream(r: &Registers, attribute: u32) -> Option<(usize, bool)> {
    let a = r[0x458 + attribute as usize];
    let buffer = (a & 0x1f) as usize;
    let is_there = r[0x700 + buffer * 4] >> 12 & 1 != 0 && a >> 6 & 1 == 0 && a >> 21 & 0x3f != 0;
    is_there.then(|| (buffer, r[0x620 + buffer] & 1 != 0))
}

impl ThreeD {
    /// Finds the attributes of some vertices that shaders wrote, and those of instances if there can be any. The others are
    /// in memory after this.
    pub(super) fn points(
        &mut self, r: &Registers, host: &mut dyn Host, attributes: &[u32], numbers: &Range<u32>, has_instances: bool,
    ) -> Points {
        let mut points = Points::default();
        if !self.storage.has_changes() {
            return points;
        }
        let mut rest = Vec::new();
        for &attribute in attributes {
            // Most are in memory for certain.
            let Some((buffer, _)) = stream(r, attribute) else { continue };
            let (start, end) = extent(r, buffer);
            if self.is_clean_stream(host, buffer, start, end) {
                continue;
            }
            match self.point(r, host, attribute, numbers).filter(|p| has_instances || !p.0.instanced) {
                Some((point, buffer, first, most)) => {
                    points.most = points.most.min(most);
                    points.all.push(point);
                    points.places.push((buffer, first));
                }
                None => rest.push(attribute),
            }
        }
        self.settle_streams(r, host, &rest);
        // That may have been all of them, and then there are no buffers to read any more.
        if self.storage.has_changes() { points } else { Points::default() }
    }

    fn point(&self, r: &Registers, host: &dyn Host, attribute: u32, numbers: &Range<u32>) -> Option<There> {
        let (buffer, instanced) = stream(r, attribute)?;
        // Only if each instance has its own.
        if instanced && r[0x703 + buffer * 4] != 1 {
            return None;
        }
        let steps = if instanced { 0 } else { (numbers.len() as u64).checked_sub(1)? };
        let a = r[0x458 + attribute as usize];
        let layout = VertexFormat::new(a >> 21 & 0x3f, a >> 27 & 7)?;
        let (offset, stride) = ((a >> 7 & 0x3fff) as u64, (r[0x700 + buffer * 4] & 0xfff) as u64);
        let start = address(r, 0x701 + buffer * 4) + if instanced { r[0x50e].wrapping_add(self.instance) } else { numbers.start } as u64 * stride;
        let size = steps * stride + offset + layout.size() as u64;
        // What is past the end would be zero.
        let end = address(r, 0x7c0 + buffer * 2) + 1;
        if start + size > end {
            return None;
        }
        let place = host.locate(start)?;
        let (at, whole) = self.storage.holding(place, size)?;
        let first = place - at + offset;
        if first % 4 != 0 || stride % 4 != 0 {
            return None;
        }
        let point = Point { attribute, stride: stride as u32 / 4, bits: layout.bits, kind: layout.kind, reversed: a >> 31 != 0, instanced };
        let more = (end - start - size).min(at + whole as u64 - place - size).checked_div(stride);
        let most = if instanced { more.map_or(u32::MAX, |more| more.min(1 << 30) as u32 + 1) } else { u32::MAX };
        Some((point, Storage { at, size: whole, data: None, kept: None, parts: Vec::new(), patch: None }, first as u32 / 4, most))
    }

    /// Settles the buffers that some attributes are read from.
    pub(super) fn settle_streams(&mut self, r: &Registers, host: &mut dyn Host, attributes: &[u32]) {
        if !self.storage.has_changes() {
            return;
        }
        let range = |&attribute: &u32| {
            let (buffer, _) = stream(r, attribute)?;
            let (start, end) = extent(r, buffer);
            (!self.is_clean_stream(host, buffer, start, end)).then(|| (start, end.saturating_sub(start)))
        };
        let ranges: Vec<_> = attributes.iter().filter_map(range).collect();
        self.settle_for(host, ranges);
    }
}
