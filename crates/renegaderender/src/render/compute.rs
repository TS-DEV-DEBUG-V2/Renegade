// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/compute.rs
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

//! Compute jobs and storage buffers on the host's GPU.

use renegademaxwell::render::Storage;

use super::*;

#[derive(Default)]
pub(super) struct Jobs {
    /// By guest address.
    buffers: HashMap<u64, wgpu::Buffer>,
    /// For places where a program expects a buffer and there is none.
    nothing: Option<wgpu::Buffer>,
}

impl GpuRenderer {
    pub(super) fn storage_buffer(&mut self, storage: Storage) -> Resource {
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC;
        let make = |contents: &[u8]| {
            let description = wgpu::util::BufferInitDescriptor { label: Some("storage"), contents, usage };
            self.device.create_buffer_init(&description)
        };
        if storage.size == 0 {
            return Resource::Storage(self.jobs.nothing.get_or_insert_with(|| make(&[0; 16])).clone());
        }
        // Waiting draws keep the old buffer, as this makes a new one.
        if let Some(data) = storage.data {
            self.jobs.buffers.insert(storage.at, make(&data));
        }
        let known = self.jobs.buffers.get(&storage.at).cloned();
        Resource::Storage(known.unwrap_or_else(|| make(&vec![0; storage.size as usize])))
    }

    /// Everything at once, as waiting for the GPU takes the longest.
    pub(super) fn read_storage(&mut self, wanted: &[(u64, u32)]) -> Vec<Option<Vec<u8>>> {
        self.flush();
        let mut total = 0;
        let places: Vec<_> = wanted
            .iter()
            .map(|(at, size)| {
                let buffer = self.jobs.buffers.get(at)?;
                let size = (*size as u64).min(buffer.size());
                total += size;
                Some((buffer, total - size, size))
            })
            .collect();
        if total == 0 {
            return vec![None; wanted.len()];
        }
        let copy = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: total,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (buffer, to, size) in places.iter().flatten() {
            encoder.copy_buffer_to_buffer(buffer, 0, &copy, *to, *size);
        }
        self.queue.submit([encoder.finish()]);
        let slice = copy.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::Maintain::Wait);
        let data = slice.get_mapped_range();
        places.iter().map(|p| p.map(|(_, from, size)| data[from as usize..(from + size) as usize].to_vec())).collect()
    }

    /// A copy of a texture that programs can write to, unless it is one already.
    fn storable(&self, texture: &wgpu::Texture) -> Option<wgpu::Texture> {
        if texture.usage().contains(wgpu::TextureUsages::STORAGE_BINDING) {
            return None;
        }
        let format = texture.format().remove_srgb_suffix();
        let other = format.add_srgb_suffix();
        let mut usage = texture.usage() | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_DST;
        let is_whole = matches!(format, wgpu::TextureFormat::R32Uint | wgpu::TextureFormat::R32Sint);
        if is_whole && self.device.features().contains(wgpu::Features::TEXTURE_ATOMIC) {
            usage |= wgpu::TextureUsages::STORAGE_ATOMIC;
        }
        let new = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image"),
            size: texture.size(),
            mip_level_count: texture.mip_level_count(),
            sample_count: 1,
            dimension: texture.dimension(),
            format,
            usage,
            view_formats: if other == format { &[] } else { std::slice::from_ref(&other) },
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for level in 0..texture.mip_level_count() {
            let from = wgpu::TexelCopyTextureInfo { mip_level: level, ..texture.as_image_copy() };
            let to = wgpu::TexelCopyTextureInfo { mip_level: level, ..new.as_image_copy() };
            let mut size = texture.size().mip_level_size(level, texture.dimension());
            size.width = size.width.max(1);
            encoder.copy_texture_to_texture(from, to, size);
        }
        self.queue.submit([encoder.finish()]);
        Some(new)
    }

    /// A texture that a program writes to. Flat ones become surfaces, like those that are drawn on.
    pub(super) fn image_view(&mut self, key: &TextureKey, shape: Shape) -> Option<wgpu::TextureView> {
        let plain = |format: wgpu::TextureFormat| Some(format.remove_srgb_suffix());
        if key.layers == 1 && !key.is_volume {
            let target = Target { at: key.at, width: key.width, height: key.height, format: key.format };
            let fits = |s: &Surface| {
                let same = s.target.format == key.format || sibling(s.target.format) == Some(key.format);
                same && [s.target.width, s.target.height] == [key.width, key.height]
            };
            if !self.targets.get(&key.at).is_some_and(fits) {
                self.create_target(target);
                // It may come from memory.
                let from = self.textures.get(key).map(|t| t.texture.clone());
                if let (Some(from), Some(to)) = (from, self.targets.get(&key.at).and_then(|s| self.storable(&s.texture))) {
                    let mut encoder = self.device.create_command_encoder(&Default::default());
                    encoder.copy_texture_to_texture(from.as_image_copy(), to.as_image_copy(), to.size());
                    self.queue.submit([encoder.finish()]);
                    self.replace(key.at, to);
                }
            }
            if let Some(new) = self.targets.get(&key.at).and_then(|s| self.storable(&s.texture)) {
                self.replace(key.at, new);
            }
            self.versions += 1;
            let version = self.versions;
            let surface = self.targets.get_mut(&key.at)?;
            surface.version = version;
            let format = plain(surface.texture.format());
            let dimension = if shape.has_layers() { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 };
            let dimension = Some(dimension);
            return Some(surface.texture.create_view(&wgpu::TextureViewDescriptor { format, dimension, ..Default::default() }));
        }
        // A program that samples it may see more of its sizes.
        let known = self.textures.keys().find(|k| TextureKey { levels: 1, ..**k } == *key).copied()?;
        if let Some(new) = self.textures.get(&known).and_then(|t| self.storable(&t.texture)) {
            self.textures.insert(known, Loaded::new(new));
        }
        let texture = &self.textures.get(&known)?.texture;
        let dimension = Some(match shape {
            Shape::Volume => wgpu::TextureViewDimension::D3,
            shape if shape.has_layers() => wgpu::TextureViewDimension::D2Array,
            _ => wgpu::TextureViewDimension::D2,
        });
        Some(texture.create_view(&wgpu::TextureViewDescriptor {
            format: plain(texture.format()),
            dimension,
            mip_level_count: Some(1),
            array_layer_count: (shape == Shape::Flat).then_some(1),
            ..Default::default()
        }))
    }

    /// Puts another texture in the place of a surface's.
    fn replace(&mut self, at: u64, texture: wgpu::Texture) {
        if let Some(surface) = self.targets.get_mut(&at) {
            let format = Some(host_format(surface.target.format));
            surface.view = texture.create_view(&wgpu::TextureViewDescriptor { format, ..Default::default() });
            surface.texture = texture;
        }
    }

    pub(super) fn run(&mut self, job: Job) {
        // What was drawn before comes first.
        self.flush();
        let slot = self.builder.request(&job.program, Recipe::Job);
        let Some(Built::Job(pipeline)) = self.builder.get(&slot) else { return };
        let pipeline = pipeline.clone();
        let mut uniforms = Vec::new();
        let mut add = |data: &[u8]| {
            let at = uniforms.len();
            uniforms.extend_from_slice(data);
            uniforms.resize(uniforms.len().next_multiple_of(ALIGNMENT), 0);
            Resource::Uniform(at, data.len())
        };
        let mut constants = job.constants.iter();
        let mut textures = job.textures.iter();
        let mut storage = job.storage.into_iter();
        let mut images = job.images.iter();
        let mut resources: Vec<Resource> = constants.next().map(|setup| add(setup)).into_iter().collect();
        for binding in &job.program.bindings {
            match binding {
                Binding::Constants { .. } => {
                    let Some(data) = constants.next() else { return };
                    resources.push(add(data));
                }
                Binding::Texture { shape, sampler: compares } => {
                    let Some((key, sampler)) = textures.next() else { return };
                    // Programs may read what they write, and then see what was there before.
                    let is_written = job.images.iter().any(|i| i.at == key.at);
                    let Some(view) = self.texture(key, *shape, is_written) else {
                        return self.report("a texture that was not uploaded");
                    };
                    resources.push(Resource::Texture(view));
                    if let Some(compares) = compares {
                        resources.push(Resource::Sampler(self.sampler(*sampler, *compares)));
                    }
                }
                Binding::Storage { .. } => {
                    let Some(storage) = storage.next() else { return };
                    resources.push(self.storage_buffer(storage));
                }
                Binding::Image { shape } => {
                    let Some(key) = images.next() else { return };
                    let Some(view) = self.image_view(key, *shape) else {
                        return self.report("an image that was not uploaded");
                    };
                    resources.push(Resource::Texture(view));
                }
            }
        }
        let description = wgpu::util::BufferInitDescriptor {
            label: Some("uniforms"),
            contents: &uniforms,
            usage: wgpu::BufferUsages::UNIFORM,
        };
        let uniforms = self.device.create_buffer_init(&description);
        let group = self.group(&pipeline.get_bind_group_layout(0), &resources, &uniforms);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            let [x, y, z] = job.groups;
            pass.dispatch_workgroups(x, y, z);
        }
        self.queue.submit([encoder.finish()]);
    }
}
