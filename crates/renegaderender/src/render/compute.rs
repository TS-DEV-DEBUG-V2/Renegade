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

use std::sync::mpsc::{channel, Sender};

use renegademaxwell::render::Storage;

use super::*;

#[derive(Default)]
pub(super) struct Jobs {
    /// By guest address.
    buffers: HashMap<u64, wgpu::Buffer>,
    /// For places where a program expects a buffer and there is none.
    nothing: Option<wgpu::Buffer>,
    /// Jobs that were not recorded yet. They all go in one pass, as each pass takes the host a while.
    waiting: Vec<(wgpu::ComputePipeline, groups::Bound, [u32; 3])>,
}

impl Jobs {
    pub fn buffer(&self, place: u64) -> Option<&wgpu::Buffer> {
        self.buffers.get(&place)
    }

    pub fn put(&mut self, place: u64, buffer: wgpu::Buffer) {
        self.buffers.insert(place, buffer);
    }
}

impl GpuRenderer {
    pub(super) fn storage_buffer(&mut self, storage: Storage) -> Resource {
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
        let device = self.device.clone();
        let make = |contents: &[u8]| {
            let description = wgpu::util::BufferInitDescriptor { label: Some("storage"), contents, usage };
            device.create_buffer_init(&description)
        };
        if let Some(kept) = &storage.kept {
            return Resource::Storage(kept.on_host(1, make).cloned().unwrap_or_else(|| make(kept)));
        }
        if storage.size == 0 {
            return Resource::Storage(self.jobs.nothing.get_or_insert_with(|| make(&[0; 16])).clone());
        }
        // Waiting draws keep the old buffer, as this makes a new one.
        let old = storage.data.and_then(|data| self.jobs.buffers.insert(storage.at, make(&data)));
        if !storage.parts.is_empty() {
            self.mix(storage.at, storage.size, &storage.parts, old);
        }
        if let Some(patch) = storage.patch.filter(|p| !p.parts.is_empty()) {
            self.mix(storage.at, storage.size, &patch.parts, Some(make(&patch.data)));
        }
        let known = self.jobs.buffers.get(&storage.at).cloned();
        Resource::Storage(known.unwrap_or_else(|| make(&vec![0; storage.size as usize])))
    }

    /// Everything at once, as waiting for the GPU takes the longest.
    pub(super) fn read_storage(&mut self, wanted: &[(u64, u32)]) -> Vec<Option<Vec<u8>>> {
        let (answer, answered) = channel();
        self.send_storage(wanted, answer);
        self.wait();
        answered.recv().unwrap_or_default()
    }

    /// Waits until the host has done everything, so that all answers are there.
    pub fn wait(&mut self) {
        self.catch_up();
        self.device.poll(wgpu::Maintain::Wait);
    }

    /// Asks for the contents of storage buffers. The answer comes from whatever makes the host look for news.
    pub fn send_storage(&mut self, wanted: &[(u64, u32)], answer: Sender<Vec<Option<Vec<u8>>>>) {
        self.flush();
        let mut total = 0;
        let places: Vec<_> = wanted
            .iter()
            .map(|(at, size)| {
                let buffer = self.jobs.buffers.get(at)?;
                let size = (*size as u64).min(buffer.size());
                total += size;
                Some((buffer.clone(), total - size, size))
            })
            .collect();
        if total == 0 {
            self.send();
            let _ = answer.send(vec![None; wanted.len()]);
            return;
        }
        let copy = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: total,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let parts: Vec<_> = places.iter().map(|p| p.as_ref().map(|(_, from, size)| *from as usize..(from + size) as usize)).collect();
        let to_copy = copy.clone();
        self.step(places.len() / 4, move |encoder| {
            for (buffer, to, size) in places.iter().flatten() {
                encoder.copy_buffer_to_buffer(buffer, 0, &to_copy, *to, *size);
            }
        });
        self.after(move || {
            let mapped = copy.clone();
            copy.slice(..).map_async(wgpu::MapMode::Read, move |result| {
                if result.is_ok() {
                    let data = mapped.slice(..).get_mapped_range();
                    let _ = answer.send(parts.into_iter().map(|p| p.map(|part| data[part].to_vec())).collect());
                }
            });
        });
        self.send();
    }

    /// A copy of a texture that programs can write to, unless it is one already.
    fn storable(&mut self, texture: wgpu::Texture) -> Option<wgpu::Texture> {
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
        self.record(|_, encoder| {
            for level in 0..texture.mip_level_count() {
                let from = wgpu::TexelCopyTextureInfo { mip_level: level, ..texture.as_image_copy() };
                let to = wgpu::TexelCopyTextureInfo { mip_level: level, ..new.as_image_copy() };
                let mut size = texture.size().mip_level_size(level, texture.dimension());
                size.width = size.width.max(1);
                encoder.copy_texture_to_texture(from, to, size);
            }
        });
        Some(new)
    }

    /// A texture that a program writes to. Flat ones become surfaces, like those that are drawn on.
    pub(super) fn image_view(&mut self, key: &TextureKey, shape: Shape) -> Option<wgpu::TextureView> {
        let plain = |format: wgpu::TextureFormat| Some(format.remove_srgb_suffix());
        if key.layers == 1 && !key.is_volume {
            let target = Target { at: key.at, width: key.width, height: key.height, format: key.format };
            let fits = |s: &Surface| {
                let same = s.target.format == key.format || sibling(s.target.format) == Some(key.format);
                let (all, own) = ([s.target.width, s.target.height], [key.width, key.height]);
                same && (all == own || narrow::part(own, all, key.format).is_some())
            };
            if !self.targets.get(&key.at).is_some_and(fits) {
                self.create_target(target);
                if let Some(native) = self.native(key.at) {
                    self.replace(key.at, native);
                }
                // It may come from memory.
                let from = self.textures.get(key).map(|t| t.texture.clone());
                let texture = self.targets.get(&key.at).map(|s| s.texture.clone());
                if let (Some(from), Some(to)) = (from, texture.and_then(|t| self.storable(t))) {
                    let to_copy = to.clone();
                    self.step(1, move |encoder| encoder.copy_texture_to_texture(from.as_image_copy(), to_copy.as_image_copy(), to_copy.size()));
                    self.replace(key.at, to);
                }
            }
            let is_larger = self.resizer.is_used && self.ratio(key.at) != 1.0;
            if let Some(native) = is_larger.then(|| self.native(key.at)).flatten() {
                self.replace(key.at, native);
            }
            let texture = self.targets.get(&key.at).map(|s| s.texture.clone());
            if let Some(new) = texture.and_then(|t| self.storable(t)) {
                self.replace(key.at, new);
            }
            self.versions += 1;
            let version = self.versions;
            let surface = self.targets.get_mut(&key.at)?;
            surface.version = version;
            let format = plain(surface.texture.format());
            let dimension = if shape.has_layers() { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 };
            let dimension = Some(dimension);
            let description = wgpu::TextureViewDescriptor { format, dimension, ..Default::default() };
            let look = (surface.texture.clone(), format, shape, true);
            return Some(self.groups.view(look, |texture| texture.create_view(&description)));
        }
        // A program that samples it may see more of its sizes.
        let known = self.textures.keys().find(|k| TextureKey { levels: 1, ..**k } == *key).copied()?;
        let texture = self.textures.get(&known).map(|t| t.texture.clone());
        if let Some(new) = texture.and_then(|t| self.storable(t)) {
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
    pub(super) fn replace(&mut self, at: u64, texture: wgpu::Texture) {
        if let Some(surface) = self.targets.get_mut(&at) {
            let format = Some(host_format(surface.target.format));
            surface.view = texture.create_view(&wgpu::TextureViewDescriptor { format, ..Default::default() });
            surface.texture = texture;
        }
    }

    /// Whether draws that wait would show something else if this job was done before them, or the job itself.
    fn minds(&self, job: &Job) -> bool {
        let batch = &self.batch;
        let is_drawn = |at: u64| batch.targets.iter().flatten().any(|t| t.at == at) || batch.depth.is_some_and(|d| d.0 == at);
        if batch.writes_storage || !job.images.is_empty() || job.textures.iter().any(|t| is_drawn(t.0.at)) {
            return true;
        }
        let kinds = job.program.bindings.iter().filter_map(|b| if let Binding::Storage { writes } = b { Some(*writes) } else { None });
        kinds.zip(&job.storage).any(|(writes, s)| writes && batch.storage.contains(&s.at))
    }

    pub(super) fn run(&mut self, mut job: Job) {
        // What was drawn before comes first, if that makes a difference. Passes take longer the more of them there are.
        if self.minds(&job) {
            self.flush();
        }
        let slot = self.builder.request(&job.program, Recipe::Job);
        let Some(Built::Job(pipeline, layout)) = self.builder.get(&slot) else { return };
        let (pipeline, layout) = (pipeline.clone(), layout.clone());
        self.tell_sizes(&job.program, &mut job.setup, &job.textures, 1.0);
        // What is known now, as the job may write to where they come from.
        let mut shared = Vec::new();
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
        let mut resources: Vec<Resource> = vec![add(&job.setup)];
        for binding in &job.program.bindings {
            match binding {
                Binding::Constants { .. } => {
                    let Some(data) = constants.next() else { return };
                    if data.parts().is_empty() {
                        resources.push(own_constants(&self.device, data, self.patience.picture()).unwrap_or_else(|| add(data)));
                        continue;
                    }
                    let own = add(data);
                    if let Resource::Uniform(at, _) = own {
                        shared.extend(self.parts_to_copy(data, at));
                    }
                    resources.push(own);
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
        let uniforms = self.put(sending::Use::Constants, &uniforms);
        self.copy_parts(shared, &uniforms);
        let bound = self.bind(layout.as_ref(), &resources, &uniforms, |i| pipeline.get_bind_group_layout(i));
        self.jobs.waiting.push((pipeline, bound, job.groups));
        // The host should start early, as the program often waits for the last one.
        const MOST: usize = 40;
        if self.jobs.waiting.len() >= MOST {
            self.send();
        }
    }

    /// Records the jobs that wait, before anything that comes after them.
    pub(super) fn record_jobs(&mut self) {
        if self.jobs.waiting.is_empty() {
            return;
        }
        let jobs = std::mem::take(&mut self.jobs.waiting);
        self.step(jobs.len(), move |encoder| {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            for (pipeline, bound, [x, y, z]) in &jobs {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bound.group, &bound.offsets);
                if let Some(samplers) = &bound.samplers {
                    pass.set_bind_group(1, samplers, &[]);
                }
                pass.dispatch_workgroups(*x, *y, *z);
            }
        });
        self.passed();
    }
}
