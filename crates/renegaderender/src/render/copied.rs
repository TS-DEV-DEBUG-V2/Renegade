// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/copied.rs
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

//! Copies of surfaces that shaders look at while something is drawn on them, or that they see differently. Most are made again
//! in each picture, such as the one of the shadows. They go into the same texture each time, as everything that draws would
//! need new groups for another one.

use super::*;

/// A copy that nothing looked at for this many pictures goes away.
const PICTURES: u32 = 16;

/// Of which surface, how large, and in which format.
type Key = (u64, wgpu::Extent3d, wgpu::TextureFormat);

struct Copy {
    /// What the surface had when it was copied.
    version: u64,
    loaded: Loaded,
    /// How many pictures ago it was used.
    unused: u32,
}

#[derive(Default)]
pub(super) struct Copies(HashMap<Key, Copy>);

impl Copies {
    /// Has to be called once for each picture.
    pub fn next_picture(&mut self) {
        self.0.retain(|_, copy| {
            copy.unused += 1;
            copy.unused <= PICTURES
        });
    }

    pub fn view(&mut self, key: &Key, shape: Shape) -> Option<wgpu::TextureView> {
        let copy = self.0.get_mut(key)?;
        copy.unused = 0;
        copy.loaded.view(shape)
    }
}

impl GpuRenderer {
    /// The texture for a copy, if it has to be made again. Everything that was handed over so far still sees the old one, as
    /// the host does everything in order. Only draws that wait would not.
    pub(super) fn copy_again(&mut self, key: Key, version: u64, usage: wgpu::TextureUsages) -> Option<wgpu::Texture> {
        if let Some(copy) = self.copies.0.get_mut(&key) {
            if copy.version == version {
                return None;
            }
            let is_it = |r: &Resource| matches!(r, Resource::Texture(view) if copy.loaded.views.values().any(|v| v == view));
            let fits = copy.loaded.texture.usage().contains(usage);
            if fits && !self.batch.draws.iter().any(|d| d.resources.iter().any(is_it)) {
                copy.version = version;
                return Some(copy.loaded.texture.clone());
            }
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("copy"),
            size: key.1,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: key.2,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
            view_formats: &[],
        });
        self.copies.0.insert(key, Copy { version, loaded: Loaded::new(texture.clone()), unused: 0 });
        Some(texture)
    }
}
