// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/counted.rs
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

//! Draws whose number of instances is only known to the host's GPU, as a job wrote it to a storage buffer.

use renegademaxwell::render::Storage;

use super::*;

/// Where the number is.
pub(super) struct Count {
    from: wgpu::Buffer,
    at: u64,
}

/// What the host reads for each of them, in words: indices, instances, and the first index, vertex and instance.
const WORDS: usize = 5;
const SIZE: u64 = WORDS as u64 * 4;
const INSTANCES: u64 = 4;

/// Where the indices of a draw are: its own buffer has them from the start, and that of the batch somewhere in it.
pub(super) fn first_index(indices: &Mesh) -> u32 {
    if let Mesh::Here(at) = indices { (at / 4) as u32 } else { 0 }
}

impl GpuRenderer {
    pub(super) fn count_at(&mut self, (storage, at): (Storage, u64)) -> Option<Count> {
        // Jobs that write there have to wait for the draw.
        self.batch.storage.insert(storage.at);
        let Resource::Storage(from) = self.storage_buffer(storage) else { return None };
        (at + 4 <= from.size()).then_some(Count { from, at })
    }

    /// Puts what the host reads for these draws in one buffer, after all jobs so far. Gives it with the place of each.
    pub(super) fn put_counts(&mut self, draws: &[Waiting]) -> Option<(wgpu::Buffer, Vec<u64>)> {
        let mut words: Vec<u32> = Vec::new();
        let mut copies = Vec::new();
        let mut places = Vec::with_capacity(draws.len());
        for draw in draws {
            let place = words.len() as u64 * 4;
            places.push(place);
            if let Some(count) = &draw.counted {
                words.extend([draw.count, 0, first_index(&draw.indices), 0, 0]);
                copies.push((count.from.clone(), count.at, place + INSTANCES));
            }
        }
        if copies.is_empty() {
            return None;
        }
        debug_assert_eq!(words.len() as u64 * 4, copies.len() as u64 * SIZE);
        let contents: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let usage = wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE;
        let description = wgpu::util::BufferInitDescriptor { label: Some("counts"), contents: &contents, usage };
        let buffer = self.device.create_buffer_init(&description);
        let to = buffer.clone();
        let check = self.sane.get_or_insert_with(|| sane::Sane::new(&self.device)).check(&self.device, &buffer, copies.len());
        self.step(copies.len() / 4, move |encoder| {
            for (from, at, place) in copies {
                encoder.copy_buffer_to_buffer(&from, at, &to, place, 4);
            }
            check(encoder);
        });
        Some((buffer, places))
    }
}
