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

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use renegademaxwell::render::{
    Area, BlendPart, Clear, ColorState, Compare, Cull, Depth, Draw, Factor, Format, Image, Operation, Renderer, Sampler, State,
    Stencil, StencilFace, StencilOperation, Target, TextureKey, Topology, Wrap,
};
use renegademaxwell::shader::{Binding, Program};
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

#[derive(Clone, PartialEq, Eq, Hash)]
struct PipelineKey {
    /// Address of the program, which its pipeline keeps in place.
    program: usize,
    state: State,
    formats: Vec<Option<Format>>,
    depth: Option<(Compare, bool, Option<Stencil>)>,
}

struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    _program: Arc<Program>,
}

struct Surface {
    target: Target,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// A draw that waits for the others.
struct Waiting {
    pipeline: Rc<Pipeline>,
    /// Where in the uniform data each binding is, or what texture and sampler it is.
    resources: Vec<Resource>,
    area: Area,
    blend_constant: [f32; 4],
    stencil_reference: u8,
    vertices: u64,
    has_vertices: bool,
    indices: std::ops::Range<u32>,
}

enum Resource {
    Uniform(usize, usize),
    Texture(wgpu::TextureView),
    Sampler(wgpu::Sampler),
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
    uniforms: Vec<u8>,
    vertices: Vec<u8>,
    indices: Vec<u32>,
}

pub struct GpuRenderer {
    device: wgpu::Device,
    depth_format: wgpu::TextureFormat,
    queue: wgpu::Queue,
    pipelines: HashMap<PipelineKey, Option<Rc<Pipeline>>>,
    samplers: HashMap<Sampler, wgpu::Sampler>,
    /// By guest address.
    targets: HashMap<u64, Surface>,
    depths: HashMap<(u64, [u32; 2]), wgpu::TextureView>,
    textures: HashMap<TextureKey, wgpu::TextureView>,
    batch: Batch,
    fill: Arc<Program>,
    readback: Option<wgpu::Buffer>,
    /// Finished pictures, of which some may still be shown, and the work that made the last one.
    images: Vec<Arc<wgpu::Texture>>,
    last_image: Option<wgpu::SubmissionIndex>,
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
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: crate::backends(), ..Default::default() });
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let adapter = instance.request_adapter(&options).await?;
        let description = wgpu::DeviceDescriptor {
            label: Some("guest"),
            required_features: adapter.features()
                & (wgpu::Features::TEXTURE_COMPRESSION_BC | wgpu::Features::DEPTH32FLOAT_STENCIL8),
            required_limits: adapter.limits(),
            memory_hints: Default::default(),
        };
        let host = adapter.get_info();
        renegadelog::info!(Gpu, "Using \"{}\" through {:?}", host.name, host.backend);
        let (device, queue) = adapter.request_device(&description, None).await.ok()?;
        // Otherwise wgpu ends the whole program. A wrong picture is better than a lost game.
        device.on_uncaptured_error(Box::new(|error| {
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
        let fill = Program { wgsl: FILL.into(), bindings: Vec::new(), attributes: Vec::new(), colors: 1 };
        let precise = device.features().contains(wgpu::Features::DEPTH32FLOAT_STENCIL8);
        let depth_format =
            if precise { wgpu::TextureFormat::Depth32FloatStencil8 } else { wgpu::TextureFormat::Depth24PlusStencil8 };
        GpuRenderer {
            depth_format,
            device,
            queue,
            pipelines: HashMap::new(),
            samplers: HashMap::new(),
            targets: HashMap::new(),
            depths: HashMap::new(),
            textures: HashMap::new(),
            batch: Batch::default(),
            fill: Arc::new(fill),
            readback: None,
            images: Vec::new(),
            last_image: None,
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

    /// Makes sure that draws go to these targets from now on.
    fn begin(&mut self, targets: &[Option<Target>], depth: Option<(u64, [u32; 2])>) {
        // A pass without depth can go on in one that has it, but not the other way around.
        let same = self.batch.targets == targets && (depth.is_none() || self.batch.depth == depth);
        if !same {
            self.flush();
            self.batch.targets = targets.to_vec();
            self.batch.depth = depth;
        }
        for &target in targets.iter().flatten() {
            if self.targets.get(&target.at).is_some_and(|s| s.target == target) {
                continue;
            }
            renegadelog::info!(Gpu, "New target {}x{}, {:?}", target.width, target.height, target.format);
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("target"),
                size: extent(target.width, target.height),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: host_format(target.format),
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            self.targets.insert(target.at, Surface { target, texture, view });
        }
        if let Some(key) = depth {
            let (device, format) = (&self.device, self.depth_format);
            self.depths.entry(key).or_insert_with(|| {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("depth"),
                    size: extent(key.1[0], key.1[1]),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                texture.create_view(&Default::default())
            });
        }
    }

    /// Sends the waiting draws to the host.
    fn flush(&mut self) {
        let batch = std::mem::take(&mut self.batch);
        renegadelog::counts::DRAWS.add(batch.draws.len() as u64);
        let clears = batch.clear_color.is_some() || batch.clear_depth.is_some() || batch.clear_stencil.is_some();
        if batch.draws.is_empty() && !clears {
            return;
        }
        let surfaces: Vec<_> = batch.targets.iter().map(|t| t.and_then(|t| self.targets.get(&t.at))).collect();
        let buffer = |label, data: &[u8], usage| {
            // Empty buffers cannot be bound.
            let contents = if data.is_empty() { &[0; 16] } else { data };
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        let uniforms = buffer("uniforms", &batch.uniforms, wgpu::BufferUsages::UNIFORM);
        let vertices = buffer("vertices", &batch.vertices, wgpu::BufferUsages::VERTEX);
        let index_bytes: Vec<u8> = batch.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let indices = buffer("indices", &index_bytes, wgpu::BufferUsages::INDEX);
        let groups: Vec<_> = batch.draws.iter().map(|d| self.bind(d, &uniforms)).collect();

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let color = |[r, g, b, a]: [f32; 4]| wgpu::Color { r: r as f64, g: g as f64, b: b as f64, a: a as f64 };
            let depth_view = batch.depth.and_then(|key| self.depths.get(&key));
            let attachments: Vec<_> = (surfaces.iter().enumerate())
                .map(|(i, surface)| {
                    let clear = batch.clear_color.filter(|_| i == 0);
                    surface.map(|surface| wgpu::RenderPassColorAttachment {
                        view: &surface.view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: clear.map_or(wgpu::LoadOp::Load, |c| wgpu::LoadOp::Clear(color(c))),
                            store: wgpu::StoreOp::Store,
                        },
                    })
                })
                .collect();
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("guest"),
                color_attachments: &attachments,
                depth_stencil_attachment: depth_view.map(|view| wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load: batch.clear_depth.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: batch.clear_stencil.map_or(wgpu::LoadOp::Load, |v| wgpu::LoadOp::Clear(v as u32)),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                ..Default::default()
            });
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            for (draw, group) in batch.draws.iter().zip(&groups) {
                pass.set_pipeline(&draw.pipeline.pipeline);
                pass.set_bind_group(0, group, &[]);
                let [x, y, w, h] = draw.area;
                pass.set_scissor_rect(x, y, w, h);
                pass.set_blend_constant(color(draw.blend_constant));
                pass.set_stencil_reference(draw.stencil_reference as u32);
                if draw.has_vertices {
                    pass.set_vertex_buffer(0, vertices.slice(draw.vertices..));
                }
                pass.draw_indexed(draw.indices.clone(), 0, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
    }

    fn bind(&self, draw: &Waiting, uniforms: &wgpu::Buffer) -> wgpu::BindGroup {
        let entries: Vec<_> = (0..)
            .zip(&draw.resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry {
                binding,
                resource: match resource {
                    Resource::Uniform(at, size) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: uniforms,
                        offset: *at as u64,
                        size: wgpu::BufferSize::new(*size as u64),
                    }),
                    Resource::Texture(view) => wgpu::BindingResource::TextureView(view),
                    Resource::Sampler(sampler) => wgpu::BindingResource::Sampler(sampler),
                },
            })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("guest"),
            layout: &draw.pipeline.pipeline.get_bind_group_layout(0),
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

    fn texture(&mut self, key: &TextureKey) -> Option<wgpu::TextureView> {
        match self.targets.get(&key.at) {
            Some(surface) => Some(surface.view.clone()),
            None => self.textures.get(key).cloned(),
        }
    }

    fn sampler(&mut self, s: Sampler) -> wgpu::Sampler {
        let wrap = |w| match w {
            Wrap::Repeat => wgpu::AddressMode::Repeat,
            Wrap::Mirror => wgpu::AddressMode::MirrorRepeat,
            Wrap::Clamp => wgpu::AddressMode::ClampToEdge,
        };
        let filter = |linear| if linear { wgpu::FilterMode::Linear } else { wgpu::FilterMode::Nearest };
        let device = &self.device;
        let make = || {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wrap(s.wrap[0]),
                address_mode_v: wrap(s.wrap[1]),
                mag_filter: filter(s.linear_magnify),
                min_filter: filter(s.linear_minify),
                mipmap_filter: filter(s.linear_levels == Some(true)),
                lod_max_clamp: if s.linear_levels.is_some() { 32.0 } else { 0.0 },
                ..Default::default()
            })
        };
        self.samplers.entry(s).or_insert_with(make).clone()
    }

    fn pipeline(&mut self, program: &Arc<Program>, state: State, depth: Option<Depth>) -> Option<Rc<Pipeline>> {
        // Every pipeline of a pass has to agree on whether there is a depth buffer.
        let depth = match (depth, self.batch.depth) {
            // The reference is not part of the pipeline.
            (Some(d), _) => Some((d.compare, d.write, d.stencil.map(|s| Stencil { reference: 0, ..s }))),
            (None, Some(_)) => Some((Compare::Always, false, None)),
            (None, None) => None,
        };
        let formats = self.batch.targets.iter().map(|t| t.map(|t| t.format)).collect();
        let key = PipelineKey { program: Arc::as_ptr(program) as usize, state, formats, depth };
        if let Some(known) = self.pipelines.get(&key) {
            return known.clone();
        }
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = create_pipeline(&self.device, program, &key, self.depth_format);
        let error = pollster::block_on(self.device.pop_error_scope());
        if let Some(error) = &error {
            renegadelog::error!(Shader, "The host does not take a translated shader: {error}\n{}", program.wgsl);
        }
        let made = error.is_none().then(|| Rc::new(Pipeline { pipeline, _program: program.clone() }));
        self.pipelines.insert(key, made.clone());
        renegadelog::counts::PIPELINES.add(1);
        renegadelog::info!(Gpu, "Built pipeline {}", self.pipelines.len());
        made
    }
}

impl Renderer for GpuRenderer {
    fn clear(&mut self, clear: Clear) {
        let at = clear.depth.map(|d| (d.0, d.1)).or(clear.stencil.map(|s| (s.0, s.1)));
        // Attachments of a pass have to have the same size.
        let Some(size) = clear.target.map(|t| [t.width, t.height]).or(at.map(|a| a.1)) else { return };
        let targets = [clear.target];
        let targets = if clear.target.is_some() { &targets[..] } else { &[] };
        self.begin(targets, at.map(|(at, _)| (at, size)));
        let whole = clear.area == [0, 0, size[0], size[1]] && matches!(clear.mask, 0 | 15);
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
            constants: vec![constants],
            textures: Vec::new(),
            vertices: Vec::new(),
            indices: vec![0, 1, 2],
        });
    }

    fn draw(&mut self, draw: Draw) {
        if draw.textures.iter().any(|(key, _)| draw.targets.iter().flatten().any(|t| t.at == key.at)) {
            return self.report("a target that is its own texture");
        }
        self.begin(&draw.targets, draw.depth.map(|d| (d.at, draw.size)));
        let Some(pipeline) = self.pipeline(&draw.program, draw.state, draw.depth) else { return };

        let mut constants = draw.constants.iter();
        let mut textures = draw.textures.iter();
        let mut resources = Vec::new();
        if let Some(setup) = constants.next() {
            resources.push(self.add_uniform(setup));
        }
        for binding in &draw.program.bindings {
            match binding {
                Binding::Constants { .. } => {
                    let Some(data) = constants.next() else { return };
                    resources.push(self.add_uniform(data));
                }
                Binding::Texture { .. } => {
                    let Some((key, sampler)) = textures.next() else { return };
                    let Some(view) = self.texture(key) else { return self.report("a texture that was not uploaded") };
                    resources.push(Resource::Texture(view));
                    resources.push(Resource::Sampler(self.sampler(*sampler)));
                }
            }
        }
        let batch = &mut self.batch;
        let first = batch.indices.len() as u32;
        batch.indices.extend_from_slice(&draw.indices);
        let vertices = batch.vertices.len() as u64;
        batch.vertices.extend_from_slice(&draw.vertices);
        batch.draws.push(Waiting {
            pipeline,
            resources,
            area: draw.area,
            blend_constant: draw.blend_constant,
            stencil_reference: draw.depth.and_then(|d| d.stencil).map_or(0, |s| s.reference),
            vertices,
            has_vertices: !draw.vertices.is_empty(),
            indices: first..batch.indices.len() as u32,
        });
    }

    fn upload(&mut self, key: TextureKey, data: &[u8]) {
        if key.format.block() != 1 && !self.device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            return self.report("a compressed texture, which this host does not have");
        }
        // Waiting draws keep the old texture, as this makes a new one.
        let block = key.format.block();
        // Compressed textures have to have whole blocks.
        let size = extent(key.width.next_multiple_of(block), key.height.next_multiple_of(block));
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("texture"),
            size,
            mip_level_count: key.levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: host_format(key.format),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut offset = 0;
        for level in 0..key.levels {
            let (width, height) = ((key.width >> level).max(1), (key.height >> level).max(1));
            let row = width.div_ceil(block) * key.format.bytes();
            let layout = wgpu::TexelCopyBufferLayout { offset, bytes_per_row: Some(row), rows_per_image: None };
            let to = wgpu::TexelCopyTextureInfo { mip_level: level, ..texture.as_image_copy() };
            let size = extent(width.next_multiple_of(block), height.next_multiple_of(block));
            self.queue.write_texture(to, data, layout, size);
            offset += row as u64 * height.div_ceil(block) as u64;
        }
        renegadelog::counts::TEXTURES.add(1);
        if !self.textures.contains_key(&key) {
            let (width, height, count) = (key.width, key.height, self.textures.len() + 1);
            renegadelog::info!(Gpu, "New texture {count}, {width}x{height}, {:?}, {} levels", key.format, key.levels);
        }
        self.textures.insert(key, texture.create_view(&Default::default()));
    }

    fn has_target(&self, at: u64) -> bool {
        self.targets.contains_key(&at)
    }

    fn written(&mut self, at: u64, size: u64) {
        // Whoever writes a surface from elsewhere replaces what was drawn on it.
        if self.targets.keys().any(|t| (at..at + size).contains(t)) {
            self.flush();
            self.targets.retain(|t, _| !(at..at + size).contains(t));
        }
    }

    fn image(&mut self, at: u64) -> Option<(Image, [u32; 2])> {
        let target = self.screen(at)?;
        self.flush();
        let texture = &self.targets[&at].texture;
        let format = texture.format().remove_srgb_suffix();
        // One that nobody shows any more.
        let is_free = |i: &Arc<wgpu::Texture>| Arc::strong_count(i) == 1 && i.size() == texture.size() && i.format() == format;
        let image = match self.images.iter().position(is_free) {
            Some(i) => self.images.remove(i),
            None => Arc::new(self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("image"),
                size: texture.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })),
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(texture.as_image_copy(), image.as_image_copy(), texture.size());
        let done = self.queue.submit([encoder.finish()]);
        // Stays no more than a frame ahead of the GPU.
        if let Some(before) = self.last_image.replace(done) {
            self.device.poll(wgpu::Maintain::WaitForSubmissionIndex(before));
        }
        const KEPT: usize = 4;
        self.images.truncate(KEPT - 1);
        self.images.insert(0, image.clone());
        Some((image, [target.width, target.height]))
    }

    fn picture(&mut self, at: u64, pixels: &mut Vec<u8>) -> Option<(u32, u32)> {
        let target = self.screen(at)?;
        self.flush();
        read_texture(&self.device, &self.queue, &self.targets[&at].texture, &mut self.readback, pixels)?;
        Some((target.width, target.height))
    }
}

/// Whether targets of this format can be shown.
pub(crate) fn is_screen(format: Format) -> bool {
    matches!(format, Format::Rgba8 | Format::Rgba8Srgb | Format::Bgra8 | Format::Bgra8Srgb)
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

fn host_format(format: Format) -> wgpu::TextureFormat {
    match format {
        Format::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
        Format::Rgba8Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
        Format::Bgra8 => wgpu::TextureFormat::Bgra8Unorm,
        Format::Bgra8Srgb => wgpu::TextureFormat::Bgra8UnormSrgb,
        Format::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
        Format::Rgb10A2 => wgpu::TextureFormat::Rgb10a2Unorm,
        Format::R8 => wgpu::TextureFormat::R8Unorm,
        Format::Rg8 => wgpu::TextureFormat::Rg8Unorm,
        Format::Bc1 => wgpu::TextureFormat::Bc1RgbaUnorm,
        Format::Bc2 => wgpu::TextureFormat::Bc2RgbaUnorm,
        Format::Bc3 => wgpu::TextureFormat::Bc3RgbaUnorm,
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

fn create_pipeline(
    device: &wgpu::Device,
    program: &Program,
    key: &PipelineKey,
    depth_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("guest"),
        source: wgpu::ShaderSource::Wgsl(program.wgsl.as_str().into()),
    });
    let attributes: Vec<_> = (0..)
        .zip(&program.attributes)
        .map(|(i, &shader_location)| wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x4,
            offset: i * 16,
            shader_location,
        })
        .collect();
    let buffers = [wgpu::VertexBufferLayout {
        array_stride: attributes.len() as u64 * 16,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    }];
    let state = &key.state;
    let targets: Vec<_> = (key.formats.iter().zip(&state.colors).enumerate())
        .map(|(i, (format, color))| {
            format.map(|format| wgpu::ColorTargetState {
                format: host_format(format),
                blend: color.blend.map(|(color, alpha)| wgpu::BlendState {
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
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: if attributes.is_empty() { &[] } else { &buffers },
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
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview: None,
        cache: None,
    })
}
