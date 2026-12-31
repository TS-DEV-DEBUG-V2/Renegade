// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/shared.rs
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

//! Constants with parts that are in storage buffers here, see `renegademaxwell::render::Shared`. They are put where other
//! constants are, and those parts are copied over them before anything reads them.

use super::*;

/// A part to copy: from where, how much, and to which byte of the constants of a batch or job.
pub(super) struct Copy {
    from: wgpu::Buffer,
    at: u64,
    size: u64,
    to: u64,
}

impl GpuRenderer {
    /// What has to be copied into constants that start at a byte of the others. The buffers are the ones of right now.
    pub(super) fn parts_to_copy(&self, data: &Kept, to: usize) -> impl Iterator<Item = Copy> + use<'_> {
        let parts = data.parts().to_vec();
        parts.into_iter().filter_map(move |part| {
            let from = self.jobs.buffer(part.place)?.clone();
            let size = (part.size as u64).min(from.size().saturating_sub(part.from as u64));
            (size != 0).then_some(Copy { from, at: part.from as u64, size, to: to as u64 + part.to as u64 })
        })
    }

    /// Copies them, after all jobs so far.
    pub(super) fn copy_parts(&mut self, parts: Vec<Copy>, constants: &sending::Place) {
        if parts.is_empty() {
            return;
        }
        let (to, at) = (constants.buffer.clone(), constants.at);
        self.step(parts.len() / 4, move |encoder| {
            for part in parts {
                encoder.copy_buffer_to_buffer(&part.from, part.at, &to, at + part.to, part.size);
            }
        });
    }
}
