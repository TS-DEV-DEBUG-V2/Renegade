// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render.rs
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

//! Draws what the 3D engine asks for. Draws on the same target are collected and go to the host together.

use std::collections::HashSet;
use std::sync::Arc;

use rustc_hash::FxHashMap as HashMap;

use renegademaxwell::render::{
    Area, BlendPart, Border, Clear, ColorState, Compare, Cull, Depth, Draw, Factor, Format, Image, Job, Kept, Kind, Operation, Part,
    Renderer, Sampler, Shape, State, Stencil, StencilFace, StencilOperation, Target, TextureKey, Topology, Wrap,
};
use renegademaxwell::shader::{Binding, Program};

mod announcer;
mod builder;
mod cache;
mod compiled;
mod compute;
#[cfg(test)]
mod costs;
mod copied;
mod counted;
mod counts;
mod contents;
mod depths;
mod finished;
mod groups;
mod handing;
mod samplers;
mod sane;
mod layouts;
mod mixed;
mod narrow;
pub(crate) use narrow::{is_like, is_part_like};
mod passes;
mod patience;
mod progress;
mod quick;
mod ready;
mod scaled;
mod sending;
mod shared;
mod stencils;
mod submit;
mod views;
mod waiting;
mod origins;

pub(crate) use announcer::Announcer;
pub use builder::Builder;
pub use progress::{building, Building};
pub use scaled::set_resolution;
use builder::{Built, DrawRecipe, Recipe, Slot};
use wgpu::util::DeviceExt;

/// Offsets of uniform data have to be multiples of this on every host.
const ALIGNMENT: usize = 256;

/// Fills an area with a color and a depth, for clears that a pass cannot do by itself.
const FILL: &str = "
struct Fill { color: vec4f, depth: vec4f }
@group(0) @binding(0) var<uniform> u: Fill;
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, u.depth.x, 1.0);
}
@fragment fn fragment() -> @location(0) vec4f { return u.color; }
";

struct Surface {
    target: Target,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Goes up with everything that is drawn on it.
    version: u64,
}

struct DepthSurface {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    version: u64,
}

/// A texture for shaders. Those made of surfaces know which versions of them they have.
struct Loaded {
    texture: wgpu::Texture,
    views: HashMap<Shape, wgpu::TextureView>,
    parts: HashMap<(u32, u32), (u64, u64)>,
}

impl Loaded {
    fn new(texture: wgpu::Texture) -> Loaded {
        Loaded { texture, views: HashMap::default(), parts: HashMap::default() }
    }

    fn view(&mut self, shape: Shape) -> Option<wgpu::TextureView> {
        let is_volume = self.texture.dimension() == wgpu::TextureDimension::D3;
        let layers = self.texture.depth_or_array_layers();
        if is_volume != (shape == Shape::Volume) || shape.is_cube() && layers < 6 {
            return None;
        }
        let texture = &self.texture;
        Some(self.views.entry(shape).or_insert_with(|| shaped_view(texture, shape)).clone())
    }
}

fn shaped_view(texture: &wgpu::Texture, shape: Shape) -> wgpu::TextureView {
    let layers = texture.depth_or_array_layers();
    let (dimension, count) = match shape {
        Shape::Flat => (wgpu::TextureViewDimension::D2, 1),
        Shape::Layers => (wgpu::TextureViewDimension::D2Array, layers),
        Shape::Cube => (wgpu::TextureViewDimension::Cube, 6),
        Shape::CubeLayers => (wgpu::TextureViewDimension::CubeArray, layers / 6 * 6),
        Shape::Volume => (wgpu::TextureViewDimension::D3, 1),
    };
    let is_depth = texture.format().has_depth_aspect();
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(dimension),
        array_layer_count: Some(count),
        // Shaders cannot see the stencil at the same time.
        aspect: if is_depth { wgpu::TextureAspect::DepthOnly } else { wgpu::TextureAspect::All },
        ..Default::default()
    })
}

/// A draw that waits for the others.
struct Waiting {
    pipeline: Arc<Slot>,
    /// Where in the uniform data each binding is, or what texture and sampler it is.
    resources: Vec<Resource>,
    area: Area,
    blend_constant: [f32; 4],
    stencil_reference: u8,
    /// `None` if there are none.
    vertices: Option<Mesh>,
    /// The same for what is new for each instance.
    rows: u64,
    has_rows: bool,
    instances: u32,
    /// Where the number of instances is, if only the GPU knows it.
    counted: Option<counted::Count>,
    indices: Mesh,
    /// How many indices.
    count: u32,
    group: u64,
}

/// Vertices or indices.
#[derive(Clone, PartialEq)]
enum Mesh {
    /// With the others of the batch, from this byte on.
    Here(u64),
    /// They stay with the host.
    Kept(wgpu::Buffer),
}

enum Resource {
    Uniform(usize, usize),
    /// Constants that have a buffer of their own, and their size.
    Constants(wgpu::Buffer, usize),
    Texture(wgpu::TextureView),
    Sampler(wgpu::Sampler),
    Storage(wgpu::Buffer),
}

/// Draws on the same targets that wait to be sent to the host.
#[derive(Default)]
struct Batch {
    targets: Vec<Option<Target>>,
    depth: Option<(u64, [u32; 2])>,
    /// For the first target.
    clear_color: Option<[f32; 4]>,
    clear_depth: Option<f32>,
    clear_stencil: Option<u8>,
    draws: Vec<Waiting>,
    /// Groups of draws that end with this.
    ended: Vec<u64>,
    /// The storage buffers that they use, and whether they write to any.
    storage: HashSet<u64>,
    writes_storage: bool,
    /// Whether anything in it changes the depth buffer.
    /// Or the stencil.
    writes_depth: bool,
    uniforms: Vec<u8>,
    /// Where in there some constants are, by their place in memory, which they keep as long as they are here.
    placed: HashMap<usize, (Arc<Kept>, usize)>,
    /// What has to be copied into the uniform data.
    shared: Vec<shared::Copy>,
    vertices: Vec<u8>,
    indices: Vec<u8>,
}

pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    builder: Arc<Builder>,
    /// Made once it is needed.
    sane: Option<sane::Sane>,
    /// By the address of the program, which the builder keeps in place.
    pipelines: HashMap<(usize, DrawRecipe), Arc<Slot>>,
    samplers: HashMap<(Sampler, bool), wgpu::Sampler>,
    groups: groups::Groups,
    patience: patience::Patience,
    views: views::Views,
    /// By guest address.
    targets: HashMap<u64, Surface>,
    depths: HashMap<(u64, [u32; 2]), DepthSurface>,
    textures: HashMap<TextureKey, Loaded>,
    /// Copies of surfaces that are drawn on while shaders look at them, and which version they have.
    copies: copied::Copies,
    resizer: scaled::Resizer,
    /// Counts what was drawn.
    versions: u64,
    batch: Batch,
    jobs: compute::Jobs,
    counts: counts::Counts,
    copier: depths::DepthCopier,
    stencils: stencils::Stencils,
    sending: sending::Sending,
    fill: Arc<Program>,
    readback: Option<wgpu::Buffer>,
    /// Finished pictures, of which some may still be shown, and the work that made the last one.
    images: Vec<Arc<wgpu::Texture>>,
    reported: HashSet<&'static str>,
}

/// The host's GPU, which the guest and the window share.
#[derive(Clone)]
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// The fastest GPU, with everything that guest graphics can use. `None` if there is none.
    pub async fn open() -> Option<Gpu> {
        let (instance, adapter) = crate::hosts::open().await?;
        let description = wgpu::DeviceDescriptor {
            label: Some("guest"),
            required_features: adapter.features()
                & (wgpu::Features::TEXTURE_COMPRESSION_BC
                    | wgpu::Features::DEPTH32FLOAT_STENCIL8
                    | wgpu::Features::FLOAT32_FILTERABLE
                    | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
                    | wgpu::Features::RG11B10UFLOAT_RENDERABLE
                    | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                    | wgpu::Features::VERTEX_WRITABLE_STORAGE
                    | wgpu::Features::TEXTURE_ATOMIC
                    | wgpu::Features::PIPELINE_CACHE
                    | wgpu::Features::SPIRV_SHADER_PASSTHROUGH
                    | wgpu::Features::BGRA8UNORM_STORAGE
                    | wgpu::Features::POLYGON_MODE_LINE
                    | wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER),
            required_limits: adapter.limits(),
            memory_hints: Default::default(),
        };
        let host = adapter.get_info();
        renegadelog::info!(Gpu, "Using \"{}\" through {:?}", host.name, host.backend);
        ready::set_host(&host);
        let (device, queue) = adapter.request_device(&description, None).await.ok()?;
        // Otherwise wgpu ends the whole program. A wrong picture is better than a lost game.
        device.on_uncaptured_error(Box::new(|error| {
            if builder::takes(&error) {
                return;
            }
            let error = error.to_string();
            let short = error.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" / ");
            renegadelog::once!(Error, Gpu, "{short}");
        }));
        Some(Gpu { instance, adapter, device, queue })
    }

    /// The pixels of an image from the renderer, as RGBA with 8 bits each, and its size.
    pub fn read(&self, image: &Image) -> Option<(Vec<u8>, [u32; 2])> {
        let texture = &crate::texture_of(image)?;
        let mut pixels = Vec::new();
        read_texture(&self.device, &self.queue, texture, &mut None, &mut pixels)?;
        Some((pixels, [texture.width(), texture.height()]))
    }
}

/// Only what drawing needs.
pub async fn open() -> Option<(wgpu::Device, wgpu::Queue)> {
    Gpu::open().await.map(|gpu| (gpu.device, gpu.queue))
}

/// Waits for the GPU and copies a texture with 4 bytes in each pixel out of it. `readback` keeps the buffer for next time.
fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    readback: &mut Option<wgpu::Buffer>,
    pixels: &mut Vec<u8>,
) -> Option<()> {
    let row = texture.width() * 4;
    let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let size = stride as u64 * texture.height() as u64;
    let buffer = match readback.take().filter(|b| b.size() == size) {
        Some(buffer) => buffer,
        None => device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        }),
    };
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result.is_ok());
    });
    device.poll(wgpu::Maintain::Wait);
    if receiver.recv() != Ok(true) {
        return None;
    }
    pixels.clear();
    for line in buffer.slice(..).get_mapped_range().chunks_exact(stride as usize) {
        pixels.extend_from_slice(&line[..row as usize]);
    }
    buffer.unmap();
    *readback = Some(buffer);
    let swapped = matches!(texture.format().remove_srgb_suffix(), wgpu::TextureFormat::Bgra8Unorm);
    for p in pixels.chunks_exact_mut(4) {
        if swapped {
            p.swap(0, 2);
        }
        p[3] = 255;
    }
    Some(())
}

impl GpuRenderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> GpuRenderer {
        let builder = Builder::new(device.clone());
        GpuRenderer::with(device, queue, builder)
    }

    /// With what builds its pipelines, which can be the same for several renderers.
    pub fn with(device: wgpu::Device, queue: wgpu::Queue, builder: Arc<Builder>) -> GpuRenderer {
        let fill = Program { wgsl: FILL.into(), bindings: Vec::new(), attributes: Vec::new(), colors: 1, origin: None };
        GpuRenderer {
            sending: sending::Sending::new(device.clone(), queue.clone()),
            builder,
            sane: None,
            device,
            queue,
            pipelines: HashMap::default(),
            samplers: HashMap::default(),
            groups: Default::default(),
            patience: Default::default(),
            views: Default::default(),
            targets: HashMap::default(),
            depths: HashMap::default(),
            textures: HashMap::default(),
            copies: Default::default(),
            resizer: Default::default(),
            versions: 0,
            batch: Batch::default(),
            jobs: Default::default(),
            counts: Default::default(),
            copier: Default::default(),
            stencils: Default::default(),
            fill: Arc::new(fill),
            readback: None,
            images: Vec::new(),
            reported: HashSet::new(),
        }
    }

    fn report(&mut self, what: &'static str) {
        if self.reported.insert(what) {
            renegadelog::warn!(Gpu, "Cannot draw something: {what}");
        }
    }

    /// A target that can be shown.
    fn screen(&mut self, at: u64) -> Option<Target> {
        let target = self.targets.get(&at)?.target;
        if !is_screen(target.format) {
            self.report("a screen of an unusual format");
            return None;
        }
        Some(target)
    }

    fn create_target(&mut self, target: Target) {
        let size = self.real_size([target.width, target.height]);
        self.create_target_of(target, size);
    }

    /// With a size that it may not keep.
    fn create_target_of(&mut self, target: Target, [width, height]: [u32; 2]) {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: host_format(target.format),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &sibling(target.format).map(host_format).into_iter().collect::<Vec<_>>(),
        });
        let view = texture.create_view(&Default::default());
        self.versions += 1;
        // Programs use memory again for something else. Only what was drawn there last counts.
        self.depths.retain(|(at, _), _| *at != target.at);
        self.targets.insert(target.at, Surface { target, texture, view, version: self.versions });
    }

    /// Makes sure that draws go to these targets from now on.
    fn begin(&mut self, targets: &[Option<Target>], depth: Option<(u64, [u32; 2])>) {
        // Nothing but clears so far, so it can still get more targets.
        let is_start = self.batch.draws.is_empty() && self.batch.targets.len() < targets.len();
        if is_start && !self.batch.targets.is_empty() && targets.starts_with(&self.batch.targets) && self.fits(targets, depth) {
            let has_same = depth.is_none() || self.batch.depth == depth || self.batch.depth.is_none();
            if has_same {
                self.batch.targets = targets.to_vec();
                self.batch.depth = self.batch.depth.or(depth);
            }
        }
        // A pass without depth can go on in one that has it, but not the other way around.
        let same = self.batch.targets == targets && (depth.is_none() || self.batch.depth == depth);
        if !same || !self.fits(targets, depth) {
            self.flush();
            self.fit(targets, depth);
            self.batch.targets = targets.to_vec();
            self.batch.depth = depth;
        }
        for &target in targets.iter().flatten() {
            if self.targets.get(&target.at).is_some_and(|s| s.target == target) {
                continue;
            }
            let old = self.targets.remove(&target.at);
            self.create_target(target);
            old.into_iter().for_each(|old| self.carry_over(old));
        }
        if let Some(key) = depth {
            // The same the other way around.
            self.targets.remove(&key.0);
            let [width, height] = self.real_size(key.1);
            let (device, format) = (&self.device, self.builder.depth_format());
            self.depths.entry(key).or_insert_with(|| {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("depth"),
                    size: extent(width, height),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = texture.create_view(&Default::default());
                DepthSurface { texture, view, version: 0 }
            });
        }
    }

    /// Sends the waiting draws to the host.
    fn flush(&mut self) {
        let mut batch = std::mem::take(&mut self.batch);
        // Those that the host does not take are left out.
        let mut left_out: Vec<u64> = Vec::new();
        let drawn_on = batch.targets.iter().flatten().map(|t| t.at).chain(batch.depth.map(|d| d.0));
        let is_usual = self.patience.is_usual(drawn_on) && !batch.writes_storage;
        batch.draws.retain(|d| {
            // Two triangles cover the whole picture, or are text.
            const FLAT: u32 = 6;
            let is_thing = d.count > FLAT && d.pipeline.has_depth();
            let is_there = self.patience.is_ready(&self.builder, &d.pipeline, is_usual && is_thing);
            if !is_there && d.group != 0 {
                left_out.push(d.group);
            }
            is_there
        });
        renegadelog::counts::DRAWS.add(batch.draws.len() as u64);
        let clears = batch.clear_color.is_some() || batch.clear_depth.is_some() || batch.clear_stencil.is_some();
        if batch.draws.is_empty() && !clears {
            self.ended(batch.ended, left_out);
            return;
        }
        // These come first, and may be enough to send everything. Nothing of this pass may be part of that, above all not
        // the question for its counts, as the host would wait for them before it gets to the pass.
        self.record_jobs();
        self.versions += 1;
        for target in batch.targets.iter().flatten() {
            if let Some(surface) = self.targets.get_mut(&target.at) {
                surface.version = self.versions;
            }
        }
        if batch.writes_depth || batch.clear_depth.is_some() || batch.clear_stencil.is_some() {
            if let Some(surface) = batch.depth.and_then(|key| self.depths.get_mut(&key)) {
                surface.version = self.versions;
            }
        }
        let first = batch.targets.iter().flatten().next().map(|t| t.at).or(batch.depth.map(|d| d.0));
        let ratio = first.map_or(1.0, |at| self.ratio(at));
        let real = batch.targets.iter().flatten().next().and_then(|t| self.targets.get(&t.at)).map(|s| &s.texture);
        let real = real.or(batch.depth.and_then(|key| self.depths.get(&key)).map(|s| &s.texture));
        let real = real.map_or([0; 2], |t| [t.width(), t.height()]);
        let uniforms = self.put(sending::Use::Constants, &batch.uniforms);
        self.copy_parts(std::mem::take(&mut batch.shared), &uniforms);
        let counted = self.put_counts(&batch.draws);
        let vertices = self.put(sending::Use::Meshes, &batch.vertices);
        let indices = self.put(sending::Use::Meshes, &batch.indices);
        let builder = self.builder.clone();
        let bind = |draw: &Waiting| {
            let Some(Built::Draw(pipeline, layouts)) = builder.get(&draw.pipeline) else {
                unreachable!("draws without a pipeline were left out")
            };
            self.bind(layouts.as_ref(), &draw.resources, &uniforms, |i| pipeline.get_bind_group_layout(i))
        };
        let groups: Vec<_> = batch.draws.iter().map(bind).collect();

        self.draw_view(&batch, &groups, &vertices, &indices, counted.as_ref());

        let counts = self.count(&batch.draws);
        for (draw, number) in batch.draws.iter().zip(counts.iter().flat_map(|c| &c.1)) {
            if draw.group != 0 && number.is_none() {
                left_out.push(draw.group);
            }
        }
        let view = |i: usize, t: &Option<Target>| {
            let surface = t.and_then(|t| self.targets.get(&t.at))?;
            Some((surface.view.clone(), batch.clear_color.filter(|_| i == 0)))
        };
        let depth = batch.depth.and_then(|key| self.depths.get(&key));
        let pass = passes::Pass {
            builder: self.builder.clone(),
            colors: batch.targets.iter().enumerate().map(|(i, t)| view(i, t)).collect(),
            depth: depth.map(|d| (d.view.clone(), batch.clear_depth, batch.clear_stencil)),
            draws: batch.draws,
            groups,
            vertices,
            indices,
            counted,
            counts,
            ratio,
            real,
        };
        self.pass(pass);
        self.ended(batch.ended, left_out);
        self.passed();
    }

    /// The groups for a draw or a job. `found` gives the layouts that the host found out, if there are no others.
    fn bind(
        &mut self,
        layouts: Option<&layouts::Layouts>,
        resources: &[Resource],
        uniforms: &sending::Place,
        found: impl Fn(u32) -> wgpu::BindGroupLayout,
    ) -> groups::Bound {
        match layouts {
            Some(layouts) if layouts.has_places => self.groups.bind(&self.device, layouts, resources, uniforms),
            Some(layouts) => {
                let samplers = self.groups.samplers(&self.device, layouts, resources);
                groups::Bound { group: self.group(&layouts.group, resources, uniforms), offsets: Vec::new(), samplers }
            }
            None => {
                let has_samplers = resources.iter().any(|r| matches!(r, Resource::Sampler(_)));
                let samplers = has_samplers.then(|| samplers::group(&self.device, &found(1), resources));
                groups::Bound { group: self.group(&found(0), resources, uniforms), offsets: Vec::new(), samplers }
            }
        }
    }

    /// With everything but samplers.
    fn group(&self, layout: &wgpu::BindGroupLayout, resources: &[Resource], uniforms: &sending::Place) -> wgpu::BindGroup {
        let mut entries = Vec::with_capacity(resources.len());
        for resource in resources {
            let resource = match resource {
                Resource::Uniform(at, size) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &uniforms.buffer,
                    offset: uniforms.at + *at as u64,
                    size: wgpu::BufferSize::new(*size as u64),
                }),
                Resource::Texture(view) => wgpu::BindingResource::TextureView(view),
                Resource::Sampler(_) => continue,
                Resource::Storage(buffer) | Resource::Constants(buffer, _) => buffer.as_entire_binding(),
            };
            entries.push(wgpu::BindGroupEntry { binding: entries.len() as u32, resource });
        }
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("guest"),
            layout,
            entries: &entries,
        })
    }

    fn add_uniform(&mut self, data: &[u8]) -> Resource {
        let uniforms = &mut self.batch.uniforms;
        let at = uniforms.len();
        uniforms.extend_from_slice(data);
        uniforms.resize(uniforms.len().next_multiple_of(ALIGNMENT), 0);
        Resource::Uniform(at, data.len())
    }

    /// Those that come again and again get a buffer of their own, and the others are not put away twice.
    fn add_constants(&mut self, data: &Arc<Kept>) -> Resource {
        let is_shared = !data.parts().is_empty();
        if let Some(own) = own_constants(&self.device, data, self.patience.picture()).filter(|_| !is_shared) {
            return own;
        }
        if let Some(&(_, at)) = self.batch.placed.get(&(Arc::as_ptr(data) as usize)) {
            return Resource::Uniform(at, data.len());
        }
        let added = self.add_uniform(data);
        if let Resource::Uniform(at, _) = added {
            if is_shared {
                let parts: Vec<_> = self.parts_to_copy(data, at).collect();
                self.batch.shared.extend(parts);
                // Jobs that write there have to wait for this.
                self.batch.storage.extend(data.parts().iter().map(|p| p.place));
            }
            self.batch.placed.insert(Arc::as_ptr(data) as usize, (data.clone(), at));
        }
        added
    }

    /// The depth buffer at an address that was drawn on last.
    fn depth_at(&self, at: u64) -> Option<(u64, [u32; 2])> {
        self.depths.iter().filter(|(k, _)| k.0 == at).max_by_key(|(_, d)| d.version).map(|(k, _)| *k)
    }

    fn texture(&mut self, key: &TextureKey, shape: Shape, is_target: bool) -> Option<wgpu::TextureView> {
        if key.format == Format::Stencil {
            return self.stencil_view(key.at, shape);
        }
        if key.layers == 1 && key.levels == 1 && !key.is_volume {
            if self.targets.get(&key.at).is_some_and(|t| is_like(&t.target, key.format)) || (key.format.can_be_depth() && self.depth_at(key.at).is_some()) {
                return self.surface_view(key, shape, is_target);
            }
        }
        self.textures.get_mut(key)?.view(shape)
    }

    /// A surface as a texture. What is being drawn on has to be copied first.
    fn surface_view(&mut self, key: &TextureKey, shape: Shape, is_target: bool) -> Option<wgpu::TextureView> {
        let depth = self.depth_at(key.at).filter(|_| !self.targets.contains_key(&key.at));
        let (texture, version) = match (self.targets.get(&key.at), depth) {
            (Some(s), _) => (s.texture.clone(), s.version),
            (_, Some(d)) => (self.depths[&d].texture.clone(), self.depths[&d].version),
            _ => return None,
        };
        // What the program thinks it is.
        let own = self.targets.get(&key.at).map(|s| [s.target.width, s.target.height]);
        let size = own.or(depth.map(|d| d.1)).unwrap_or([texture.width(), texture.height()]);
        let part = narrow::part([key.width, key.height], size, key.format);
        if !is_target && part.is_none() {
            let other = self.targets.get(&key.at).and_then(|s| sibling(s.target.format)).filter(|&f| f == key.format);
            if shape == Shape::Flat && other.is_none() && depth.is_none() {
                return self.targets.get(&key.at).map(|s| s.view.clone());
            }
            if let Some(format) = other.map(host_format) {
                let description = wgpu::TextureViewDescriptor {
                    format: Some(format),
                    dimension: (shape == Shape::Layers).then_some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                };
                return Some(self.groups.view((texture, Some(format), shape, false), |t| t.create_view(&description)));
            }
            let is_possible = !shape.is_cube() && shape != Shape::Volume;
            return is_possible.then(|| self.groups.view((texture, None, shape, false), |t| shaped_view(t, shape)));
        }
        let is_depth = texture.format().has_depth_aspect();
        let ratio = self.ratio(key.at);
        let real = [texture.width(), texture.height()];
        let part = part.map(|p| std::array::from_fn(|i| ((p[i] as f32 * ratio).round() as u32).min(real[i])));
        let [width, height] = part.unwrap_or(real);
        let size = extent(width, height);
        // One without the curve for screens can be read with it, and the other way around.
        let format = match self.targets.get(&key.at).map(|s| s.target.format) {
            _ if is_depth => depths::FORMAT,
            Some(f) if f == key.format || sibling(f) == Some(key.format) => host_format(key.format),
            _ => texture.format(),
        };
        let copied = (key.at, size, format);
        let usage = if is_depth { wgpu::TextureUsages::RENDER_ATTACHMENT } else { wgpu::TextureUsages::COPY_DST };
        if let Some(copy) = self.copy_again(copied, version, usage) {
            if is_depth {
                self.record(|this, encoder| this.copier.copy(&this.device, encoder, &texture, &copy, (0, 0)));
            } else {
                self.step(1, move |encoder| encoder.copy_texture_to_texture(texture.as_image_copy(), copy.as_image_copy(), size));
            }
        }
        self.copies.view(&copied, shape)
    }

    fn sampler(&mut self, mut s: Sampler, compares: bool) -> wgpu::Sampler {
        let has_border = self.device.features().contains(wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER);
        let wrap = |w| match w {
            Wrap::Border if has_border => wgpu::AddressMode::ClampToBorder,
            Wrap::Repeat => wgpu::AddressMode::Repeat,
            Wrap::Mirror => wgpu::AddressMode::MirrorRepeat,
            Wrap::Clamp | Wrap::Border => wgpu::AddressMode::ClampToEdge,
        };
        let filter = |linear| if linear { wgpu::FilterMode::Linear } else { wgpu::FilterMode::Nearest };
        let device = &self.device;
        let [least, most] = s.levels.map(|l| l as f32 / 256.0);
        let all_linear = s.linear_magnify && s.linear_minify && s.linear_levels == Some(true);
        s.anisotropy = crate::tweaks::anisotropy(s.anisotropy as u32, all_linear && !compares) as _;
        let make = || {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wrap(s.wrap[0]),
                address_mode_v: wrap(s.wrap[1]),
                mag_filter: filter(s.linear_magnify),
                min_filter: filter(s.linear_minify),
                mipmap_filter: filter(s.linear_levels == Some(true)),
                address_mode_w: wrap(s.wrap[2]),
                lod_min_clamp: if s.linear_levels.is_some() { least } else { 0.0 },
                lod_max_clamp: if s.linear_levels.is_some() { most } else { 0.0 },
                compare: compares.then(|| host_compare(s.compare)),
                anisotropy_clamp: s.anisotropy as u16,
                border_color: (has_border && s.wrap.contains(&Wrap::Border)).then_some(match s.border {
                    Border::Transparent => wgpu::SamplerBorderColor::TransparentBlack,
                    Border::Black => wgpu::SamplerBorderColor::OpaqueBlack,
                    Border::White => wgpu::SamplerBorderColor::OpaqueWhite,
                }),
                ..Default::default()
            })
        };
        self.samplers.entry((s, compares)).or_insert_with(make).clone()
    }
    /// Copies what was drawn into the parts of a texture.
    fn compose_parts(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        key: TextureKey,
        parts: &[Part],
        native: &HashMap<u64, wgpu::Texture>,
    ) {
        for part in parts {
            let (texture, version) = match (self.targets.get(&part.at), self.depth_at(part.at)) {
                (Some(s), _) if key.format != Format::Depth => (s.texture.clone(), s.version),
                (_, Some(d)) if key.format == Format::Depth => (self.depths[&d].texture.clone(), self.depths[&d].version),
                _ => continue,
            };
            let texture = native.get(&part.at).cloned().unwrap_or(texture);
            let loaded = self.textures.entry(key).or_insert_with(|| {
                // Drawn parts decide the format, as nothing else may be copied into it.
                let is_depth = key.format == Format::Depth;
                let mut description = description(&key, if is_depth { depths::FORMAT } else { texture.format() });
                if is_depth {
                    description.usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT;
                }
                Loaded::new(self.device.create_texture(&description))
            });
            let place = (part.layer, part.level);
            if loaded.parts.get(&place) == Some(&(part.at, version)) {
                continue;
            }
            let size = extent((key.width >> part.level).max(1), (key.height >> part.level).max(1));
            let fits = texture.size().width >= size.width && texture.size().height >= size.height;
            let is_depth = texture.format().has_depth_aspect();
            let same = is_depth || texture.format().remove_srgb_suffix() == loaded.texture.format().remove_srgb_suffix();
            if !fits || !same {
                self.report("a texture whose parts were drawn differently");
                continue;
            }
            loaded.parts.insert(place, (part.at, version));
            if is_depth {
                self.copier.copy(&self.device, encoder, &texture, &loaded.texture, place);
                continue;
            }
            let to = wgpu::TexelCopyTextureInfo {
                mip_level: part.level,
                origin: wgpu::Origin3d { x: 0, y: 0, z: part.layer },
                ..loaded.texture.as_image_copy()
            };
            encoder.copy_texture_to_texture(texture.as_image_copy(), to, size);
        }
    }

    fn pipeline(&mut self, program: &Arc<Program>, state: State, depth: Option<Depth>, instanced: u32) -> Arc<Slot> {
        let recipe = recipe(state, &self.batch.targets, depth, self.batch.depth.is_some(), instanced);
        let key = (Arc::as_ptr(program) as usize, recipe);
        if let Some(known) = self.pipelines.get(&key) {
            return known.clone();
        }
        let slot = self.builder.request(program, Recipe::Draw(key.1.clone()));
        self.pipelines.insert(key, slot.clone());
        slot
    }
}

/// What the pipeline of a draw is made of, in a pass with these targets and maybe a depth buffer.
fn recipe(state: State, targets: &[Option<Target>], depth: Option<Depth>, has_depth: bool, instanced: u32) -> DrawRecipe {
    // Every pipeline of a pass has to agree on whether there is a depth buffer.
    let depth = match depth {
        // The reference is not part of the pipeline.
        Some(d) => Some((d.compare, d.write, d.stencil.map(|s| Stencil { reference: 0, ..s }))),
        None => has_depth.then_some((Compare::Always, false, None)),
    };
    DrawRecipe { state, formats: targets.iter().map(|t| t.map(|t| t.format)).collect(), depth, instanced }
}

/// The components that a format has, as bits of a mask.
fn channels(format: Format) -> u32 {
    match format {
        Format::R8 | Format::R16Float | Format::R32Float => 1,
        Format::Rg8 | Format::Rg16Float | Format::Rg32Float => 3,
        Format::Rg11B10Float => 7,
        _ => 15,
    }
}

/// A buffer only for some constants, if they come often enough.
fn own_constants(device: &wgpu::Device, data: &Kept, picture: u32) -> Option<Resource> {
    const PICTURES: u32 = 4;
    // Few bytes are copied in no time, but each set of buffers needs a group, and that takes as long as dozens of kilobytes.
    const LEAST: usize = 8 << 10;
    if data.len() < LEAST {
        return None;
    }
    let usage = wgpu::BufferUsages::UNIFORM;
    let make = |contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("constants"), contents, usage })
    };
    // Many draws of a picture have the same, like the camera. The next picture has others, and groups with them would not
    // fit any more.
    data.lasts(picture, PICTURES).then(|| data.on_host(0, make)).flatten().map(|buffer| Resource::Constants(buffer.clone(), data.len()))
}

/// Puts something where draws can read it: into a buffer of its own if it comes again and again, or else into the batch.
fn mesh(device: &wgpu::Device, data: &Kept, usage: wgpu::BufferUsages, batch: &mut Vec<u8>) -> Mesh {
    let make = |contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("mesh"), contents, usage })
    };
    if let Some(buffer) = (!data.is_empty()).then(|| data.on_host(1, make)).flatten() {
        return Mesh::Kept(buffer.clone());
    }
    let at = batch.len() as u64;
    batch.extend_from_slice(data);
    Mesh::Here(at)
}

impl Renderer for GpuRenderer {
    fn clear(&mut self, clear: Clear) {
        let at = clear.depth.map(|d| (d.0, d.1)).or(clear.stencil.map(|s| (s.0, s.1)));
        // Attachments of a pass have to have the same size.
        let Some(size) = clear.target.map(|t| [t.width, t.height]).or(at.map(|a| a.1)) else { return };
        let targets = [clear.target];
        let targets = if clear.target.is_some() { &targets[..] } else { &[] };
        self.begin(targets, at.map(|(at, _)| (at, size)));
        let whole = clear.area == [0, 0, size[0], size[1]] && (clear.mask == 0 || clear.target.is_none_or(|t| clear.mask & channels(t.format) == channels(t.format)));
        if whole && self.batch.draws.is_empty() {
            if clear.mask != 0 && clear.target.is_some() {
                self.batch.clear_color = Some(clear.color);
            }
            self.batch.clear_depth = clear.depth.map(|d| d.2).or(self.batch.clear_depth);
            self.batch.clear_stencil = clear.stencil.map(|s| s.2).or(self.batch.clear_stencil);
            return;
        }
        let color = ColorState { blend: None, mask: clear.mask };
        let state = State {
            topology: Topology::Triangles,
            colors: vec![color; targets.len()],
            cull: None,
            front_is_clockwise: false,
            bias: None,
        };
        let value = clear.depth.map_or(0.0, |d| d.2);
        let replace = StencilFace {
            compare: Compare::Always,
            fail: StencilOperation::Replace,
            depth_fail: StencilOperation::Replace,
            pass: StencilOperation::Replace,
        };
        let stencil = clear.stencil.map(|s| Stencil {
            front: replace,
            back: replace,
            read_mask: 0xff,
            write_mask: 0xff,
            reference: s.2,
        });
        let constants: Vec<u8> =
            clear.color.iter().chain(&[value, 0.0, 0.0, 0.0]).flat_map(|v| v.to_le_bytes()).collect();
        self.draw(Draw {
            program: self.fill.clone(),
            state,
            targets: targets.to_vec(),
            size,
            depth: at.map(|(at, _)| Depth { at, compare: Compare::Always, write: clear.depth.is_some(), stencil }),
            area: clear.area,
            blend_constant: [0.0; 4],
            setup: constants,
            constants: Vec::new(),
            textures: Vec::new(),
            storage: Vec::new(),
            images: Vec::new(),
            instanced: 0,
            rows: Vec::new(),
            instances: 1,
            counted: None,
            vertices: Default::default(),
            indices: renegademaxwell::render::numbers(&[0, 1, 2]),
            group: 0,
        });
    }

    fn draw(&mut self, mut draw: Draw) {
        let depth = draw.depth.map(|d| (d.at, draw.size));
        self.begin(&draw.targets, depth);
        // Shaders may look at what is drawn on, and then see what was there before this draw.
        let is_target = |key: &TextureKey| {
            let is_flat = key.layers == 1 && key.levels == 1;
            draw.images.iter().any(|i| i.at == key.at) || is_flat && (draw.targets.iter().flatten().any(|t| t.at == key.at) || self.batch.depth.is_some_and(|d| d.0 == key.at))
        };
        let own: Vec<bool> = draw.textures.iter().map(|(key, _)| is_target(key)).collect();
        let changed = draw.textures.iter().zip(&own).any(|((key, _), &own)| {
            let is_color = self.targets.contains_key(&key.at);
            let clears = self.batch.clear_depth.is_some() || self.batch.clear_stencil.is_some() || self.batch.clear_color.is_some();
            own && (clears || if is_color { !self.batch.draws.is_empty() } else { self.batch.writes_depth })
        });
        // What it writes to must not be used by others in the same pass.
        if changed || !draw.images.is_empty() {
            let (targets, depth) = (self.batch.targets.clone(), self.batch.depth);
            self.flush();
            self.begin(&targets, depth);
        }
        let pipeline = self.pipeline(&draw.program, draw.state, draw.depth, draw.instanced);

        let mut constants = draw.constants.iter();
        let mut textures = draw.textures.iter().zip(own);
        let mut storage = draw.storage.into_iter();
        let mut images = draw.images.iter();
        let mut resources = Vec::new();
        let target = draw.targets.iter().flatten().next().map(|t| t.at).or(draw.depth.map(|d| d.at));
        let ratio = target.map_or(1.0, |at| self.ratio(at));
        self.tell_sizes(&draw.program, &mut draw.setup, &draw.textures, ratio);
        resources.push(self.add_uniform(&draw.setup));
        for binding in &draw.program.bindings {
            match binding {
                Binding::Constants { .. } => {
                    let Some(data) = constants.next() else { return };
                    resources.push(self.add_constants(data));
                }
                Binding::Texture { shape, sampler: compares } => {
                    let Some(((key, sampler), own)) = textures.next() else { return };
                    let Some(view) = self.texture(key, *shape, own) else {
                        return self.report("a texture that was not uploaded");
                    };
                    resources.push(Resource::Texture(view));
                    if let Some(compares) = compares {
                        resources.push(Resource::Sampler(self.sampler(*sampler, *compares)));
                    }
                }
                Binding::Storage { writes } => {
                    let Some(storage) = storage.next() else { return };
                    self.batch.writes_storage |= writes;
                    if storage.size != 0 && storage.kept.is_none() {
                        self.batch.storage.insert(storage.at);
                    }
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
        let counted = match draw.counted.map(|c| self.count_at(c)) {
            Some(None) => return self.report("a number of instances that is not there"),
            count => count.flatten(),
        };
        let batch = &mut self.batch;
        batch.writes_depth |= draw.depth.is_some_and(|d| d.write || d.stencil.is_some_and(|s| s.write_mask != 0));
        let indices = mesh(&self.device, &draw.indices, wgpu::BufferUsages::INDEX, &mut batch.indices);
        let vertices = mesh(&self.device, &draw.vertices, wgpu::BufferUsages::VERTEX, &mut batch.vertices);
        let rows = batch.vertices.len() as u64;
        batch.vertices.extend_from_slice(&draw.rows);
        batch.draws.push(Waiting {
            pipeline,
            resources,
            area: draw.area,
            blend_constant: draw.blend_constant,
            stencil_reference: draw.depth.and_then(|d| d.stencil).map_or(0, |s| s.reference),
            vertices: (!draw.vertices.is_empty()).then_some(vertices),
            rows,
            has_rows: !draw.rows.is_empty(),
            instances: draw.instances,
            counted,
            indices,
            count: draw.indices.len() as u32 / 4,
            group: draw.group,
        });
        if !draw.images.is_empty() {
            self.flush();
        }
    }

    fn compute(&mut self, job: Job) {
        self.run(job);
    }

    fn storage(&mut self, buffers: &[(u64, u32)]) -> Vec<Option<Vec<u8>>> {
        self.read_storage(buffers)
    }

    fn can_count(&self) -> bool {
        true
    }

    fn end_count(&mut self, group: u64) {
        self.batch.ended.push(group);
    }

    fn is_seen(&mut self, group: u64) -> Option<bool> {
        self.is_group_seen(group)
    }

    fn upload(&mut self, key: TextureKey, data: &[u8]) {
        if key.format.block() != 1 && !self.device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            return self.report("a compressed texture, which this host does not have");
        }
        let format = host_format(key.format);
        if !self.device.features().contains(format.required_features()) {
            return self.report("a texture of a format that this host does not have");
        }
        // Waiting draws keep the old texture, as this makes a new one.
        let block = key.format.block();
        let texture = self.device.create_texture(&description(&key, format));
        let mut offset = 0;
        for level in 0..key.levels {
            let (width, height) = ((key.width >> level).max(1), (key.height >> level).max(1));
            let layers = if key.is_volume { (key.layers >> level).max(1) } else { key.layers };
            let row = width.div_ceil(block) * key.format.bytes();
            let rows = height.div_ceil(block);
            // Direct3D wants every layer to start at a multiple of 512 bytes, which wgpu does not see to for small ones.
            const PLACEMENT: u32 = 512;
            let is_even = key.is_volume || (row.next_multiple_of(256) as u64 * rows as u64) % PLACEMENT as u64 == 0;
            let (times, together) = if is_even { (1, layers) } else { (layers, 1) };
            for layer in 0..times {
                let layout = wgpu::TexelCopyBufferLayout { offset, bytes_per_row: Some(row), rows_per_image: Some(rows) };
                let origin = wgpu::Origin3d { x: 0, y: 0, z: layer };
                let to = wgpu::TexelCopyTextureInfo { mip_level: level, origin, ..texture.as_image_copy() };
                let size = wgpu::Extent3d {
                    width: width.next_multiple_of(block),
                    height: height.next_multiple_of(block),
                    depth_or_array_layers: together,
                };
                self.queue.write_texture(to, data, layout, size);
                offset += row as u64 * rows as u64 * together as u64;
            }
        }
        renegadelog::counts::TEXTURES.add(1);
        if !self.textures.contains_key(&key) {
            let (width, height, count) = (key.width, key.height, self.textures.len() + 1);
            renegadelog::debug!(Gpu, "New texture {count}, {width}x{height}, {:?}, {} levels", key.format, key.levels);
        }
        self.textures.insert(key, Loaded::new(texture));
    }

    fn start(&mut self, target: Target, pixels: Vec<u8>) {
        // What waits still goes to the old one.
        self.flush();
        // It gets its real size when something is drawn on it.
        self.create_target_of(target, [target.width, target.height]);
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(target.width * target.format.bytes()),
            rows_per_image: Some(target.height),
        };
        let texture = &self.targets[&target.at].texture;
        self.queue.write_texture(texture.as_image_copy(), &pixels, layout, extent(target.width, target.height));
    }

    fn has_target(&self, at: u64) -> bool {
        self.targets.contains_key(&at)
    }

    fn surface(&self, at: u64) -> Option<Kind> {
        let color = self.targets.get(&at).map(|s| s.target.format.kind());
        color.or_else(|| self.depth_at(at).map(|_| Kind::Depth))
    }

    fn can_be(&self, at: u64, _: [u32; 2], format: Format) -> bool {
        self.targets.get(&at).is_none_or(|t| is_like(&t.target, format))
    }

    fn can_be_part(&self, at: u64, size: [u32; 2], format: Format) -> bool {
        self.targets.get(&at).is_none_or(|t| is_part_like(&t.target, size, format))
    }

    fn has_surfaces(&self, at: u64, size: u64) -> bool {
        self.targets.keys().chain(self.depths.keys().map(|(at, _)| at)).any(|t| (at..at + size).contains(t))
    }

    fn compose(&mut self, key: TextureKey, parts: &[Part]) {
        let waits = |at| self.batch.targets.iter().flatten().any(|t| t.at == at) || self.batch.depth.is_some_and(|d| d.0 == at);
        if parts.iter().any(|p| waits(p.at)) {
            self.flush();
        }
        // Parts have the size that the program thinks.
        let mut native = HashMap::default();
        for part in parts {
            if !self.resizer.is_used || self.ratio(part.at) == 1.0 {
                continue;
            }
            let version = self.targets.get(&part.at).map(|s| s.version);
            let version = version.or(self.depth_at(part.at).map(|d| self.depths[&d].version)).unwrap_or(0);
            let known = self.textures.get(&key).and_then(|t| t.parts.get(&(part.layer, part.level)));
            if known != Some(&(part.at, version)) {
                native.extend(self.native(part.at).map(|t| (part.at, t)));
            }
        }
        self.record(|this, encoder| this.compose_parts(encoder, key, parts, &native));
    }

    fn written(&mut self, at: u64, size: u64) {
        // Whoever writes a surface from elsewhere replaces what was drawn on it.
        if self.has_surfaces(at, size) {
            self.flush();
            self.targets.retain(|t, _| !(at..at + size).contains(t));
            self.depths.retain(|(t, _), _| !(at..at + size).contains(t));
        }
    }

    fn image(&mut self, at: u64) -> Option<(Image, [u32; 2])> {
        let target = self.screen(at)?;
        let (tell, image) = std::sync::mpsc::channel();
        self.image_then(at, move |image| drop(tell.send(image)));
        Some((image.recv().ok()??, [target.width, target.height]))
    }

    fn contents(&mut self, at: u64) -> Option<renegademaxwell::render::Contents> {
        self.bring_back(at)
    }

    fn picture(&mut self, at: u64, pixels: &mut Vec<u8>) -> Option<(u32, u32)> {
        self.screen(at)?;
        self.flush();
        self.send();
        self.catch_up();
        let texture = &self.targets[&at].texture;
        read_texture(&self.device, &self.queue, texture, &mut self.readback, pixels)?;
        Some((texture.width(), texture.height()))
    }
}

/// Whether targets of this format can be shown.
pub(crate) fn is_screen(format: Format) -> bool {
    matches!(format, Format::Rgba8 | Format::Rgba8Srgb | Format::Bgra8 | Format::Bgra8Srgb)
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

/// A texture that shaders can use and that can be filled.
fn description(key: &TextureKey, format: wgpu::TextureFormat) -> wgpu::TextureDescriptor<'static> {
    // Compressed textures have to have whole blocks.
    let block = key.format.block();
    wgpu::TextureDescriptor {
        label: Some("texture"),
        size: wgpu::Extent3d {
            width: key.width.next_multiple_of(block),
            height: key.height.next_multiple_of(block),
            depth_or_array_layers: key.layers,
        },
        mip_level_count: key.levels,
        sample_count: 1,
        dimension: if key.is_volume { wgpu::TextureDimension::D3 } else { wgpu::TextureDimension::D2 },
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    }
}

/// The same format with or without the curve for screens.
fn sibling(format: Format) -> Option<Format> {
    Some(match format {
        Format::Rgba8 => Format::Rgba8Srgb,
        Format::Rgba8Srgb => Format::Rgba8,
        Format::Bgra8 => Format::Bgra8Srgb,
        Format::Bgra8Srgb => Format::Bgra8,
        _ => return None,
    })
}

/// Whether the host can mix new colors with old ones.
fn can_blend(format: Format) -> bool {
    use Format::*;
    format.kind() == Kind::Float && !matches!(format, R32Float | Rg32Float | Rgba32Float)
}

fn host_format(format: Format) -> wgpu::TextureFormat {
    use wgpu::TextureFormat as F;
    match format {
        Format::Rgba8 => F::Rgba8Unorm,
        Format::Rgba8Srgb => F::Rgba8UnormSrgb,
        Format::Bgra8 => F::Bgra8Unorm,
        Format::Bgra8Srgb => F::Bgra8UnormSrgb,
        Format::Rgb10A2 => F::Rgb10a2Unorm,
        Format::Rgb10A2Uint => F::Rgb10a2Uint,
        Format::Rg11B10Float => F::Rg11b10Ufloat,
        Format::Rgb9E5 => F::Rgb9e5Ufloat,
        Format::R8 => F::R8Unorm,
        Format::Rg8 => F::Rg8Unorm,
        Format::R16 => F::R16Unorm,
        Format::Rg16 => F::Rg16Unorm,
        Format::Rgba16 => F::Rgba16Unorm,
        Format::Bc1 => F::Bc1RgbaUnorm,
        Format::Bc1Srgb => F::Bc1RgbaUnormSrgb,
        Format::Bc2 => F::Bc2RgbaUnorm,
        Format::Bc2Srgb => F::Bc2RgbaUnormSrgb,
        Format::Bc3 => F::Bc3RgbaUnorm,
        Format::Bc3Srgb => F::Bc3RgbaUnormSrgb,
        Format::Bc4 => F::Bc4RUnorm,
        Format::Bc4Snorm => F::Bc4RSnorm,
        Format::Bc5 => F::Bc5RgUnorm,
        Format::Bc5Snorm => F::Bc5RgSnorm,
        Format::Bc6 => F::Bc6hRgbUfloat,
        Format::Bc6Signed => F::Bc6hRgbFloat,
        Format::Bc7 => F::Bc7RgbaUnorm,
        Format::Bc7Srgb => F::Bc7RgbaUnormSrgb,
        Format::Depth => F::Depth32FloatStencil8,
        Format::Stencil => F::R8Uint,
        Format::Rgba8Snorm => F::Rgba8Snorm,
        Format::Rgba8Uint => F::Rgba8Uint,
        Format::Rgba8Sint => F::Rgba8Sint,
        Format::R8Snorm => F::R8Snorm,
        Format::R8Uint => F::R8Uint,
        Format::R8Sint => F::R8Sint,
        Format::Rg8Snorm => F::Rg8Snorm,
        Format::Rg8Uint => F::Rg8Uint,
        Format::Rg8Sint => F::Rg8Sint,
        Format::R16Snorm => F::R16Snorm,
        Format::R16Uint => F::R16Uint,
        Format::R16Sint => F::R16Sint,
        Format::Rg16Snorm => F::Rg16Snorm,
        Format::Rg16Uint => F::Rg16Uint,
        Format::Rg16Sint => F::Rg16Sint,
        Format::Rgba16Snorm => F::Rgba16Snorm,
        Format::Rgba16Uint => F::Rgba16Uint,
        Format::Rgba16Sint => F::Rgba16Sint,
        Format::R16Float => F::R16Float,
        Format::Rg16Float => F::Rg16Float,
        Format::Rgba16Float => F::Rgba16Float,
        Format::R32Uint => F::R32Uint,
        Format::R32Sint => F::R32Sint,
        Format::R32Float => F::R32Float,
        Format::Rg32Uint => F::Rg32Uint,
        Format::Rg32Sint => F::Rg32Sint,
        Format::Rg32Float => F::Rg32Float,
        Format::Rgba32Uint => F::Rgba32Uint,
        Format::Rgba32Sint => F::Rgba32Sint,
        Format::Rgba32Float => F::Rgba32Float,
    }
}

fn host_compare(compare: Compare) -> wgpu::CompareFunction {
    use wgpu::CompareFunction as C;
    match compare {
        Compare::Never => C::Never,
        Compare::Less => C::Less,
        Compare::Equal => C::Equal,
        Compare::LessEqual => C::LessEqual,
        Compare::Greater => C::Greater,
        Compare::NotEqual => C::NotEqual,
        Compare::GreaterEqual => C::GreaterEqual,
        Compare::Always => C::Always,
    }
}

fn host_blend((operation, src, dst): BlendPart) -> wgpu::BlendComponent {
    use wgpu::{BlendFactor as F, BlendOperation as O};
    let factor = |f| match f {
        Factor::Zero => F::Zero,
        Factor::One => F::One,
        Factor::Source => F::Src,
        Factor::OneMinusSource => F::OneMinusSrc,
        Factor::SourceAlpha => F::SrcAlpha,
        Factor::OneMinusSourceAlpha => F::OneMinusSrcAlpha,
        Factor::Target => F::Dst,
        Factor::OneMinusTarget => F::OneMinusDst,
        Factor::TargetAlpha => F::DstAlpha,
        Factor::OneMinusTargetAlpha => F::OneMinusDstAlpha,
        Factor::SourceAlphaSaturated => F::SrcAlphaSaturated,
        Factor::Constant => F::Constant,
        Factor::OneMinusConstant => F::OneMinusConstant,
    };
    let operation = match operation {
        Operation::Add => O::Add,
        Operation::Subtract => O::Subtract,
        Operation::ReverseSubtract => O::ReverseSubtract,
        Operation::Min => O::Min,
        Operation::Max => O::Max,
    };
    // The host wants no factors where they do nothing.
    let (src, dst) = if matches!(operation, O::Min | O::Max) { (Factor::One, Factor::One) } else { (src, dst) };
    wgpu::BlendComponent { src_factor: factor(src), dst_factor: factor(dst), operation }
}

fn host_stencil(face: StencilFace) -> wgpu::StencilFaceState {
    use wgpu::StencilOperation as S;
    let operation = |o| match o {
        StencilOperation::Keep => S::Keep,
        StencilOperation::Zero => S::Zero,
        StencilOperation::Replace => S::Replace,
        StencilOperation::Increment => S::IncrementClamp,
        StencilOperation::Decrement => S::DecrementClamp,
        StencilOperation::Invert => S::Invert,
        StencilOperation::IncrementWrap => S::IncrementWrap,
        StencilOperation::DecrementWrap => S::DecrementWrap,
    };
    wgpu::StencilFaceState {
        compare: host_compare(face.compare),
        fail_op: operation(face.fail),
        depth_fail_op: operation(face.depth_fail),
        pass_op: operation(face.pass),
    }
}

/// The attributes for each vertex, and those for each instance.
fn vertex_attributes(program: &Program, instanced: u32) -> [Vec<wgpu::VertexAttribute>; 2] {
    [false, true].map(|for_instances| {
        let own = (0..).zip(&program.attributes).filter(|(i, _)| (instanced >> i & 1 != 0) == for_instances);
        let attribute = |(i, (_, &shader_location)): (u64, (i32, &u32))| wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x4,
            offset: i * 16,
            shader_location,
        };
        (0..).zip(own).map(attribute).collect()
    })
}

fn vertex_buffers(attributes: &[Vec<wgpu::VertexAttribute>; 2]) -> Vec<wgpu::VertexBufferLayout<'_>> {
    let steps = [wgpu::VertexStepMode::Vertex, wgpu::VertexStepMode::Instance];
    (attributes.iter().zip(steps))
        .filter(|(attributes, _)| !attributes.is_empty())
        .map(|(attributes, step_mode)| wgpu::VertexBufferLayout {
            array_stride: attributes.len() as u64 * 16,
            step_mode,
            attributes,
        })
        .collect()
}

fn create_pipeline(
    device: &wgpu::Device,
    program: &Program,
    key: &DrawRecipe,
    depth_format: wgpu::TextureFormat,
    layout: Option<&layouts::Layouts>,
    cache: Option<&wgpu::PipelineCache>,
    modules: &ready::Modules,
) -> wgpu::RenderPipeline {
    let layout = layout.map(|layout| layouts::pipeline(device, layout));
    let attributes = vertex_attributes(program, key.instanced);
    let buffers = vertex_buffers(&attributes);
    let state = &key.state;
    let targets: Vec<_> = (key.formats.iter().zip(&state.colors).enumerate())
        .map(|(i, (format, color))| {
            format.map(|format| wgpu::ColorTargetState {
                format: host_format(format),
                blend: color.blend.filter(|_| can_blend(format)).map(|(color, alpha)| wgpu::BlendState {
                    color: host_blend(color),
                    alpha: host_blend(alpha),
                }),
                // Targets that the shader has no color for stay as they are.
                write_mask: wgpu::ColorWrites::from_bits_truncate(if i < program.colors { color.mask } else { 0 }),
            })
        })
        .collect();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("guest"),
        layout: layout.as_ref(),
        vertex: wgpu::VertexState {
            module: modules.of(ready::Stage::Vertex),
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: match state.topology {
                Topology::Points => wgpu::PrimitiveTopology::PointList,
                Topology::Lines => wgpu::PrimitiveTopology::LineList,
                Topology::Triangles => wgpu::PrimitiveTopology::TriangleList,
            },
            front_face: if state.front_is_clockwise { wgpu::FrontFace::Cw } else { wgpu::FrontFace::Ccw },
            cull_mode: state.cull.map(|c| match c {
                Cull::Front => wgpu::Face::Front,
                Cull::Back => wgpu::Face::Back,
            }),
            ..Default::default()
        },
        depth_stencil: key.depth.map(|(compare, write, stencil)| wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: write,
            depth_compare: host_compare(compare),
            stencil: stencil.map_or(Default::default(), |s| wgpu::StencilState {
                front: host_stencil(s.front),
                back: host_stencil(s.back),
                read_mask: s.read_mask as u32,
                write_mask: s.write_mask as u32,
            }),
            bias: state.bias.map_or(Default::default(), |b| wgpu::DepthBiasState {
                constant: b.constant,
                slope_scale: f32::from_bits(b.slope),
                clamp: f32::from_bits(b.most),
            }),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: modules.of(ready::Stage::Fragment),
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview: None,
        cache,
    })
}
