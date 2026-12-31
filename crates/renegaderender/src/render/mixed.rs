// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/mixed.rs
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

//! Storage buffers that are put together from others, see `renegademaxwell::render::Storage::parts`.

use renegademaxwell::render::Shared;

use super::*;

impl GpuRenderer {
    /// Copies parts of other buffers into one, after all jobs so far. `before` was at the same place until now.
    pub(super) fn mix(&mut self, at: u64, size: u32, parts: &[Shared], before: Option<wgpu::Buffer>) {
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
        // Draws that wait have to see what was there before.
        let is_used = self.batch.storage.contains(&at);
        let old = self.jobs.buffer(at).cloned();
        let to = match &old {
            Some(old) if !is_used => old.clone(),
            _ => {
                let size = old.as_ref().map_or(size as u64, |b| b.size());
                self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("storage"), size, usage, mapped_at_creation: false })
            }
        };
        let to_copy = to.clone();
        let find = |part: &Shared| {
            let from = if part.place == at { before.as_ref() } else { self.jobs.buffer(part.place) }?;
            let left = from.size().saturating_sub(part.from as u64).min(to_copy.size().saturating_sub(part.to as u64));
            let size = (part.size as u64).min(left);
            (size != 0).then(|| (from.clone(), part.from as u64, part.to as u64, size))
        };
        let copies: Vec<_> = parts.iter().filter_map(find).collect();
        self.step(copies.len() / 4, move |encoder| {
            if let Some(old) = old.filter(|_| is_used) {
                encoder.copy_buffer_to_buffer(&old, 0, &to_copy, 0, old.size());
            }
            for (buffer, from, to, size) in copies {
                encoder.copy_buffer_to_buffer(&buffer, from, &to_copy, to, size);
            }
        });
        self.jobs.put(at, to);
    }
}
