// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/groups.rs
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

//! Groups of what shaders get bound, and views of textures. The host takes a while to make either, and most draws use the
//! same ones as in the last picture, so they are kept for as long as they are used.

use super::*;

/// How many draws, and how many pictures, before those that were not used in the meantime go away. What they show stays in
/// memory until then.
const MOST_USES: u32 = 1 << 15;
const PICTURES: u32 = 4;

/// What makes a group different from others. Constants only count by their size, as their place is given for each draw.
struct Known {
    layout: wgpu::BindGroupLayout,
    parts: Vec<Part>,
    group: wgpu::BindGroup,
    used: bool,
}

pub(super) enum Part {
    Uniform(wgpu::Buffer, usize),
    Texture(wgpu::TextureView),
    Storage(wgpu::Buffer),
}

/// What a view shows: a texture, as which format, in which shape, and whether programs write to it.
pub(super) type Look = (wgpu::Texture, Option<wgpu::TextureFormat>, Shape, bool);

#[derive(Default)]
pub(super) struct Groups {
    /// By their numbers, which can be the same for several.
    known: HashMap<u64, Vec<Known>>,
    views: HashMap<Look, (wgpu::TextureView, bool)>,
    samplers: samplers::Samplers,
    uses: u32,
    pictures: u32,
}

/// What a draw binds.
#[derive(Clone, PartialEq)]
pub(super) struct Bound {
    pub group: wgpu::BindGroup,
    pub offsets: Vec<u32>,
    /// The second group, if there are samplers.
    pub samplers: Option<wgpu::BindGroup>,
}

impl Groups {
    /// Has to be called once for each picture.
    pub fn next_picture(&mut self) {
        self.pictures += 1;
        if self.pictures >= PICTURES {
            self.sweep();
        }
    }

    fn sweep(&mut self) {
        (self.pictures, self.uses) = (0, 0);
        self.known.retain(|_, same| {
            same.retain_mut(|g| std::mem::take(&mut g.used));
            !same.is_empty()
        });
        self.views.retain(|_, (_, used)| std::mem::take(used));
        self.samplers.sweep();
    }

    pub fn view(&mut self, look: Look, make: impl FnOnce(&wgpu::Texture) -> wgpu::TextureView) -> wgpu::TextureView {
        if let Some((view, used)) = self.views.get_mut(&look) {
            *used = true;
            return view.clone();
        }
        let view = make(&look.0);
        self.views.insert(look, (view.clone(), true));
        view
    }

    /// The group for the samplers among these.
    pub fn samplers(&mut self, device: &wgpu::Device, layouts: &layouts::Layouts, resources: &[Resource]) -> Option<wgpu::BindGroup> {
        layouts.samplers.as_ref().map(|layout| self.samplers.bind(device, layout, resources))
    }

    /// The groups for some resources with a layout that has places for constants.
    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        layouts: &layouts::Layouts,
        resources: &[Resource],
        uniforms: &sending::Place,
    ) -> Bound {
        let (layout, offsets) = (&layouts.group, quick::offsets(resources, uniforms));
        self.uses += 1;
        if self.uses >= MOST_USES {
            self.sweep();
        }
        let samplers = self.samplers(device, layouts, resources);
        let number = quick::number(layout, resources, uniforms);
        let same = self.known.entry(number).or_default();
        if let Some(known) = same.iter_mut().find(|g| g.layout == *layout && quick::is_same(&g.parts, resources, uniforms)) {
            known.used = true;
            return Bound { group: known.group.clone(), offsets, samplers };
        }
        let part = |resource: &Resource| match resource {
            Resource::Uniform(_, size) => Some(Part::Uniform(uniforms.buffer.clone(), *size)),
            Resource::Constants(buffer, size) => Some(Part::Uniform(buffer.clone(), *size)),
            Resource::Texture(view) => Some(Part::Texture(view.clone())),
            Resource::Sampler(_) => None,
            Resource::Storage(buffer) => Some(Part::Storage(buffer.clone())),
        };
        let parts: Vec<_> = resources.iter().filter_map(part).collect();
        let entries: Vec<_> = (0..)
            .zip(&parts)
            .map(|(binding, part)| wgpu::BindGroupEntry {
                binding,
                resource: match part {
                    Part::Uniform(buffer, size) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(*size as u64),
                    }),
                    Part::Texture(view) => wgpu::BindingResource::TextureView(view),
                    Part::Storage(buffer) => buffer.as_entire_binding(),
                },
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("guest"), layout, entries: &entries });
        same.push(Known { layout: layout.clone(), parts, group: group.clone(), used: true });
        Bound { group, offsets, samplers }
    }
}
