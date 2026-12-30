// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/sending.rs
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

//! What goes to the host together. Handing over work takes the host a while, whether it is much or little, so the passes
//! of a whole picture go at once. So does what they read: it is collected in a few large buffers that are used again.

use super::*;

/// How large the buffers are, unless something needs more.
const CHUNK: usize = 4 << 20;
/// Passes after which the host gets something to do, even though the picture is not finished.
const MOST_PASSES: usize = 48;

/// A buffer that fills up.
struct Chunk {
    buffer: wgpu::Buffer,
    /// What will be in it once the commands run.
    data: Vec<u8>,
    size: usize,
}

/// Where data is that was put away.
#[derive(Clone)]
pub(super) struct Place {
    pub buffer: wgpu::Buffer,
    pub at: u64,
    pub size: u64,
}

impl Place {
    /// All of it from here on.
    pub fn from(&self, at: u64) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.at + at..self.at + self.size)
    }
}

#[derive(Default)]
pub(super) struct Sending {
    commands: Option<wgpu::CommandEncoder>,
    passes: usize,
    /// The last one is the one that is being filled.
    chunks: Vec<Chunk>,
    /// Those that the host has everything of. What is written to them next comes after all that was sent before.
    free: Vec<Chunk>,
}

impl GpuRenderer {
    /// Puts data for the next commands where they can read it.
    pub(super) fn put(&mut self, data: &[u8]) -> Place {
        // Nothing that is empty can be bound.
        let data = if data.is_empty() { &[0; 16] } else { data };
        let s = &mut self.sending;
        if s.chunks.last().is_none_or(|c| c.data.len() + data.len() > c.size) {
            let chunk = s.free.iter().position(|c| c.size >= data.len()).map(|i| s.free.swap_remove(i));
            let chunk = chunk.unwrap_or_else(|| {
                let size = data.len().next_multiple_of(ALIGNMENT).max(CHUNK);
                use wgpu::BufferUsages as Usage;
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("data"),
                    size: size as u64,
                    usage: Usage::UNIFORM | Usage::VERTEX | Usage::INDEX | Usage::COPY_DST,
                    mapped_at_creation: false,
                });
                Chunk { buffer, data: Vec::with_capacity(size), size }
            });
            s.chunks.push(chunk);
        }
        let chunk = s.chunks.last_mut().unwrap();
        let at = chunk.data.len();
        chunk.data.extend_from_slice(data);
        chunk.data.resize(chunk.data.len().next_multiple_of(ALIGNMENT), 0);
        Place { buffer: chunk.buffer.clone(), at: at as u64, size: data.len() as u64 }
    }

    /// Adds commands to those that go to the host next.
    pub(super) fn record<T>(&mut self, commands: impl FnOnce(&mut Self, &mut wgpu::CommandEncoder) -> T) -> T {
        self.record_jobs();
        let encoder = self.sending.commands.take();
        let mut encoder = encoder.unwrap_or_else(|| self.device.create_command_encoder(&Default::default()));
        let out = commands(self, &mut encoder);
        self.sending.commands = Some(encoder);
        out
    }

    /// Counts a pass, and does not let too many wait.
    pub(super) fn passed(&mut self) {
        self.sending.passes += 1;
        if self.sending.passes >= MOST_PASSES {
            self.send();
        }
    }

    /// Hands over everything that was recorded.
    pub(super) fn send(&mut self) -> Option<wgpu::SubmissionIndex> {
        self.record_jobs();
        let s = &mut self.sending;
        s.passes = 0;
        let commands = s.commands.take()?;
        for mut chunk in s.chunks.drain(..) {
            self.queue.write_buffer(&chunk.buffer, 0, &chunk.data);
            chunk.data.clear();
            // Unusually large ones are not worth keeping.
            if chunk.size <= CHUNK {
                s.free.push(chunk);
            }
        }
        Some(self.queue.submit([commands.finish()]))
    }
}
