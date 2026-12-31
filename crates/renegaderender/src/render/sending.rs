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
/// How much a thread gets to record at once, in draws. A step is as much work as a few of them.
const ENOUGH: usize = 64;
const STEP: usize = 4;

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

pub(super) struct Sending {
    /// What was recorded here, and comes last.
    commands: Option<wgpu::CommandEncoder>,
    /// Or what others are going to record next, and how much that is.
    steps: Vec<passes::Step>,
    work: usize,
    /// What comes before those, in this order.
    pieces: Vec<passes::Piece>,
    recorders: passes::Recorders,
    submitter: submit::Submitter,
    passes: usize,
    /// The last one is the one that is being filled.
    chunks: Vec<Chunk>,
    /// Those that the host has everything of. What is written to them next comes after all that was sent before.
    free: Vec<Chunk>,
    after: Vec<submit::After>,
}

impl Sending {
    pub fn new(queue: wgpu::Queue) -> Sending {
        Sending {
            commands: None,
            steps: Vec::new(),
            work: 0,
            pieces: Vec::new(),
            recorders: Default::default(),
            submitter: submit::Submitter::new(queue),
            passes: 0,
            chunks: Vec::new(),
            free: Vec::new(),
            after: Vec::new(),
        }
    }

    /// Ends what is being recorded, here or elsewhere, so that something else can come after it.
    fn cut(&mut self, device: &wgpu::Device) {
        self.pieces.extend(self.commands.take().map(passes::Piece::Here));
        self.work = 0;
        if !self.steps.is_empty() {
            let piece = self.recorders.take(device, std::mem::take(&mut self.steps));
            self.pieces.push(piece);
        }
    }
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

    /// Adds commands to those that go to the host next. They are recorded right now, so `step` is better where it can be used.
    pub(super) fn record<T>(&mut self, commands: impl FnOnce(&mut Self, &mut wgpu::CommandEncoder) -> T) -> T {
        self.record_jobs();
        if !self.sending.steps.is_empty() {
            self.sending.cut(&self.device);
        }
        let encoder = self.sending.commands.take();
        let mut encoder = encoder.unwrap_or_else(|| self.device.create_command_encoder(&Default::default()));
        let out = commands(self, &mut encoder);
        self.sending.commands = Some(encoder);
        out
    }

    /// The same for commands that another thread records. `work` is how many draws they are.
    pub(super) fn step(&mut self, work: usize, commands: impl FnOnce(&mut wgpu::CommandEncoder) + Send + 'static) {
        self.record_jobs();
        let s = &mut self.sending;
        if s.commands.is_some() {
            s.cut(&self.device);
        }
        s.steps.push(Box::new(commands));
        s.work += work + STEP;
        if s.work >= ENOUGH {
            s.cut(&self.device);
        }
    }

    /// Does something once the host has all commands so far. They still have to be sent.
    pub(super) fn after(&mut self, then: impl FnOnce() + Send + 'static) {
        self.sending.after.push(Box::new(then));
    }

    /// Adds a pass, with the counts and the buffer that they go to.
    pub(super) fn pass(&mut self, pass: passes::Pass, counting: Option<(counts::Counting, wgpu::Buffer)>) -> Option<(counts::Counting, wgpu::Buffer)> {
        let resolve = counting.as_ref().map(|(counting, buffer)| self.resolve(counting, buffer.clone()));
        self.step(pass.draws.len(), move |encoder| {
            pass.record(encoder);
            if let Some(resolve) = resolve {
                resolve(encoder);
            }
        });
        counting
    }

    /// Counts a pass, and does not let too many wait.
    pub(super) fn passed(&mut self) {
        self.sending.passes += 1;
        if self.sending.passes >= MOST_PASSES {
            self.send();
        }
    }

    /// Hands over everything so far. The host may get it a little later, see `catch_up`.
    pub(super) fn send(&mut self) {
        self.record_jobs();
        let s = &mut self.sending;
        s.passes = 0;
        s.cut(&self.device);
        for (buffer, data) in s.submitter.free() {
            // Unusually large ones are not worth keeping.
            let size = buffer.size() as usize;
            if size <= CHUNK {
                s.free.push(Chunk { buffer, data, size });
            }
        }
        if s.pieces.is_empty() && s.after.is_empty() {
            return;
        }
        let data = s.chunks.drain(..).map(|c| (c.buffer, c.data)).collect();
        s.submitter.send(submit::Package { data, pieces: std::mem::take(&mut s.pieces), after: std::mem::take(&mut s.after) });
    }

    /// Waits until the host has everything that was sent.
    pub(super) fn catch_up(&mut self) -> Option<wgpu::SubmissionIndex> {
        self.sending.submitter.catch_up()
    }
}
