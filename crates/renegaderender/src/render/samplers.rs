// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/samplers.rs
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

//! Groups of samplers. Draws use the same few sets of them over and over. DirectX 12 has room for 2048 samplers in all
//! groups together, which a large scene would use up if each draw had them next to its textures.

use std::hash::{Hash, Hasher};

use rustc_hash::FxHasher;

use super::*;

struct Known {
    samplers: Vec<wgpu::Sampler>,
    group: wgpu::BindGroup,
    used: bool,
}

/// The groups that there are, by a number that can be the same for several.
#[derive(Default)]
pub(super) struct Samplers {
    known: HashMap<u64, Vec<Known>>,
}

fn among(resources: &[Resource]) -> impl Iterator<Item = &wgpu::Sampler> {
    resources.iter().filter_map(|r| if let Resource::Sampler(sampler) = r { Some(sampler) } else { None })
}

/// A new group for the samplers among these.
pub(super) fn group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, resources: &[Resource]) -> wgpu::BindGroup {
    let entry = |(binding, sampler)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::Sampler(sampler) };
    let entries: Vec<_> = (0..).zip(among(resources)).map(entry).collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("samplers"), layout, entries: &entries })
}

impl Samplers {
    /// The samplers alone say which group it is: a host only has one layout for all that look the same.
    pub fn bind(&mut self, device: &wgpu::Device, layout: &wgpu::BindGroupLayout, resources: &[Resource]) -> wgpu::BindGroup {
        let mut hasher = FxHasher::default();
        among(resources).for_each(|sampler| sampler.hash(&mut hasher));
        let same = self.known.entry(hasher.finish()).or_default();
        if let Some(known) = same.iter_mut().find(|k| k.samplers.iter().eq(among(resources))) {
            known.used = true;
            return known.group.clone();
        }
        let group = group(device, layout, resources);
        same.push(Known { samplers: among(resources).cloned().collect(), group: group.clone(), used: true });
        group
    }

    /// Forgets those that were not used since the last time.
    pub fn sweep(&mut self) {
        self.known.retain(|_, same| {
            same.retain_mut(|k| std::mem::take(&mut k.used));
            !same.is_empty()
        });
    }
}
