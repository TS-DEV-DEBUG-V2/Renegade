// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/render/jobs.rs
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

//! Work for the host's GPU that does not draw.

use std::sync::Arc;

use super::{Kept, Sampler, TextureKey};
use crate::shader::Program;

/// Guest memory that shaders reach by address.
#[derive(Clone, Debug)]
pub struct Storage {
    /// Where it is, which names it.
    pub at: u64,
    /// In bytes, a multiple of 4. Zero if there is nothing.
    pub size: u32,
    /// What it holds, unless the renderer has that already.
    pub data: Option<Vec<u8>>,
    /// What it holds if it is in no guest memory, and nobody writes to it. The place does not matter then.
    pub kept: Option<Arc<Kept>>,
    /// What the renderer has to copy into it first, from other buffers.
    pub parts: Vec<super::Shared>,
    /// What the program changed in it since shaders did.
    pub patch: Option<Patch>,
}

/// Bytes that go over what a buffer has. The places of the parts name that buffer, but they start in `data`.
#[derive(Clone, Default, Debug)]
pub struct Patch {
    pub data: Vec<u8>,
    pub parts: Vec<super::Shared>,
}

/// The pixels of a surface as programs would find them in memory, but one line after the other.
pub struct Contents {
    pub data: Vec<u8>,
    /// Bytes of each pixel.
    pub unit: usize,
    /// In pixels.
    pub width: usize,
    pub height: usize,
}

impl Contents {
    pub fn line(&self, y: usize) -> &[u8] {
        let size = self.width * self.unit;
        self.data.get(y * size..(y + 1) * size).unwrap_or(&[])
    }
}

pub struct Job {
    pub program: Arc<Program>,
    pub groups: [u32; 3],
    /// Contents of binding 0.
    pub setup: Vec<u8>,
    /// Contents of the constant buffers, in the order of the program's bindings.
    pub constants: Vec<Arc<Kept>>,
    pub textures: Vec<(TextureKey, Sampler)>,
    pub storage: Vec<Storage>,
    /// Textures that the program writes to.
    pub images: Vec<TextureKey>,
}
