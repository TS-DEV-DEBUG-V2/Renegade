// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/views.rs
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

//! Debug views, see `crate::debug`. What they show is drawn a second time, into a layer that goes over the finished
//! picture. The picture itself stays as it is, so that a program that looks at it sees nothing of this.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use crate::debug::{view, View};

use super::builder::{DrawRecipe, Recipe};
use super::*;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

struct Layer {
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    size: [u32; 2],
}

/// One draw as it is done again.
struct Again {
    pipeline: wgpu::RenderPipeline,
    bound: groups::Bound,
    vertices: Option<Mesh>,
    rows: Option<u64>,
    indices: Mesh,
    count: u32,
    instances: u32,
    counted: Option<(wgpu::Buffer, u64)>,
    area: Area,
    color: wgpu::Color,
}

/// The pipeline that a draw has otherwise, and whether things that are far have small numbers in the layer.
type Key = (usize, bool);
type Job = (Key, Arc<Slot>, View);

/// Threads that make the pipelines. What is not there yet is not shown yet. They end with this.
struct Makers {
    jobs: Sender<Job>,
    done: Receiver<(Key, Option<wgpu::RenderPipeline>)>,
}

impl Makers {
    fn new(device: &wgpu::Device, builder: &Arc<Builder>) -> Makers {
        const COUNT: usize = 3;
        let ((jobs, waiting), (tell, done)) = (channel::<Job>(), channel());
        let waiting = Arc::new(Mutex::new(waiting));
        for _ in 0..COUNT {
            let (waiting, tell, device, builder) = (waiting.clone(), tell.clone(), device.clone(), builder.clone());
            let work = move || loop {
                let job = waiting.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok((key, slot, view)) = job else { return };
                if tell.send((key, make_pipeline(&device, &builder, &slot, view, key.1))).is_err() {
                    return;
                }
            };
            let _ = std::thread::Builder::new().name("views".into()).spawn(work);
        }
        Makers { jobs, done }
    }
}

#[derive(Default)]
pub(super) struct Views {
    shown: View,
    layer: Option<Layer>,
    /// The size of the last picture as the program sees it, and as it is.
    size: Option<([u32; 2], [u32; 2])>,
    /// Whether the layer has something of this picture, and whether things that are far have small numbers there.
    is_used: bool,
    is_reversed: bool,
    /// `None` for those that are not there yet, or cannot be shown. The other one stays in place with it, so that no new one
    /// gets the same address.
    pipelines: HashMap<Key, (Arc<Slot>, Option<wgpu::RenderPipeline>)>,
    makers: Option<Makers>,
    finishers: HashMap<(wgpu::TextureFormat, View), wgpu::RenderPipeline>,
    /// How many draws there were in this picture.
    draws: u32,
}

/// Colors that are easy to tell apart, also when one follows the other.
fn color(number: u32) -> wgpu::Color {
    let hue = (number as f64 * 0.618_034).fract() * 6.0;
    let part = |shift: f64| (((hue + shift) % 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0) * 0.8 + 0.2;
    wgpu::Color { r: part(0.0), g: part(4.0), b: part(2.0), a: 0.75 }
}

/// Whether a target of this size can be the scene of a picture. Mirrors and shadows have other shapes. Some programs save
/// time by drawing only every second column or line, and make up the others from the picture before.
fn shows_the_scene(size: [u32; 2], picture: [u32; 2]) -> bool {
    let shape = size[0] as f32 * picture[1] as f32 / (size[1] as f32 * picture[0] as f32);
    [0.5, 1.0, 2.0].iter().any(|usual| (shape / usual - 1.0).abs() < 0.03)
}

/// Whether a draw is part of what a view shows.
fn belongs(view: View, recipe: &DrawRecipe, count: u32, is_asked: bool, size: [u32; 2], picture: [u32; 2]) -> bool {
    let has_color = recipe.formats.iter().zip(&recipe.state.colors).any(|(f, c)| f.is_some() && c.mask != 0);
    let is_alike = shows_the_scene(size, picture);
    let is_large = size[0] * 3 >= picture[0] && size[1] * 3 >= picture[1];
    const FLAT: u32 = 6;
    if recipe.state.topology != Topology::Triangles || !is_alike {
        return false;
    }
    // Lights are shapes too, but they only look at what is there.
    let is_solid = matches!(recipe.depth, Some((compare, writes, _)) if writes && compare != Compare::Always || compare == Compare::Equal);
    match view {
        View::Off => false,
        View::Boxes => is_asked && !has_color,
        View::Overdraw => has_color && is_large && recipe.depth.is_some() && count > FLAT,
        _ => has_color && is_large && is_solid && count > FLAT,
    }
}

impl GpuRenderer {
    /// Draws a batch again if a view is on. `counts` has the numbers of instances that only the host's GPU knows.
    pub(super) fn draw_view(
        &mut self,
        batch: &Batch,
        groups: &[groups::Bound],
        vertices: &sending::Place,
        indices: &sending::Place,
        counts: Option<&(wgpu::Buffer, Vec<u64>)>,
    ) {
        let now = view();
        if now != self.views.shown {
            self.views = Views { shown: now, size: self.views.size, ..Default::default() };
        }
        let made: Vec<_> = self.views.makers.iter().flat_map(|m| m.done.try_iter()).collect();
        for (key, pipeline) in made {
            if let Some(known) = self.views.pipelines.get_mut(&key) {
                known.1 = pipeline;
            }
        }
        let Some((picture, real)) = self.views.size.filter(|_| now != View::Off) else { return };
        let size = batch.targets.iter().flatten().next().map(|t| [t.width, t.height]).or(batch.depth.map(|d| d.1));
        let Some(size) = size.filter(|s| s[0] != 0 && s[1] != 0) else { return };
        let mut all = Vec::new();
        for (i, (draw, bound)) in batch.draws.iter().zip(groups).enumerate() {
            let Recipe::Draw(recipe) = draw.pipeline.recipe() else { continue };
            if !belongs(now, recipe, draw.count, draw.group != 0, size, picture) {
                continue;
            }
            if !self.views.is_used && all.is_empty() {
                self.views.is_reversed = matches!(recipe.depth, Some((Compare::Greater | Compare::GreaterEqual, ..)));
            }
            let Some(pipeline) = self.view_pipeline(&draw.pipeline) else { continue };
            self.views.draws += 1;
            let line = |r, g, b| wgpu::Color { r, g, b, a: 1.0 };
            all.push(Again {
                pipeline,
                bound: bound.clone(),
                vertices: draw.vertices.clone(),
                rows: draw.has_rows.then_some(draw.rows),
                indices: draw.indices.clone(),
                count: draw.count,
                instances: draw.instances,
                counted: counts.filter(|_| draw.counted.is_some()).map(|c| (c.0.clone(), c.1[i])),
                area: draw.area,
                color: match now {
                    // Where many are behind each other, it gets brighter.
                    View::Boxes => wgpu::Color { r: 0.0, g: 0.6, b: 0.1, a: 0.12 },
                    View::Wires => wgpu::Color { a: 0.6, ..line(0.2, 0.9, 1.0) },
                    View::Overdraw => line(1.0, 1.0, 1.0),
                    _ => color(self.views.draws),
                },
            });
        }
        if all.is_empty() {
            return;
        }
        let (color, depth) = self.view_layer(real);
        let (is_first, far) = (!std::mem::replace(&mut self.views.is_used, true), if self.views.is_reversed { 0.0 } else { 1.0 });
        let (vertices, indices) = (vertices.clone(), indices.clone());
        self.step(all.len(), move |encoder| {
            let load = if is_first { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
            let depth_load = if is_first { wgpu::LoadOp::Clear(far) } else { wgpu::LoadOp::Load };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("view"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations { load: depth_load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            for draw in &all {
                draw.record(&mut pass, &vertices, &indices, size, real);
            }
        });
    }

    fn view_layer(&mut self, size: [u32; 2]) -> (wgpu::TextureView, wgpu::TextureView) {
        if self.views.layer.as_ref().is_none_or(|l| l.size != size) {
            let make = |format, usage| {
                let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("view"),
                    size: extent(size[0], size[1]),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                });
                texture.create_view(&Default::default())
            };
            let layer = Layer {
                color: make(COLOR, wgpu::TextureUsages::TEXTURE_BINDING),
                depth: make(DEPTH, wgpu::TextureUsages::empty()),
                size,
            };
            (self.views.layer, self.views.is_used) = (Some(layer), false);
        }
        let layer = self.views.layer.as_ref().unwrap();
        (layer.color.clone(), layer.depth.clone())
    }

    fn view_pipeline(&mut self, slot: &Arc<Slot>) -> Option<wgpu::RenderPipeline> {
        let key = (Arc::as_ptr(slot) as usize, self.views.is_reversed);
        if let Some((_, known)) = self.views.pipelines.get(&key) {
            return known.clone();
        }
        let makers = self.views.makers.get_or_insert_with(|| Makers::new(&self.device, &self.builder));
        let _ = makers.jobs.send((key, slot.clone(), self.views.shown));
        self.views.pipelines.insert(key, (slot.clone(), None));
        None
    }

    /// Puts the layer over a finished picture. `size` is what the program thinks that it has.
    pub(super) fn finish_view(&mut self, picture: &wgpu::Texture, size: [u32; 2]) {
        let part = renegademaxwell::shown::part_of(size);
        self.views.size = Some(([part[2], part[3]], [picture.width(), picture.height()]));
        self.views.draws = 0;
        let shown = self.views.shown;
        if !std::mem::take(&mut self.views.is_used) || !picture.usage().contains(wgpu::TextureUsages::RENDER_ATTACHMENT) {
            return;
        }
        let Some(layer) = self.views.layer.as_ref().filter(|l| l.size == [picture.width(), picture.height()]) else { return };
        let (device, format) = (&self.device, picture.format());
        let pipeline = self.views.finishers.entry((format, shown)).or_insert_with(|| finisher(device, format, shown)).clone();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&layer.color) }],
        });
        let to = picture.create_view(&Default::default());
        let ratio = [picture.width() as f32 / size[0] as f32, picture.height() as f32 / size[1] as f32];
        let [x, y, w, h] = std::array::from_fn(|i| part[i] as f32 * ratio[i % 2]);
        self.step(1, move |encoder| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("view"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &to,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        });
    }
}

/// The same vertices as in another pipeline, but only one color.
fn make_pipeline(device: &wgpu::Device, builder: &Builder, slot: &Arc<Slot>, view: View, is_reversed: bool) -> Option<wgpu::RenderPipeline> {
    let Recipe::Draw(recipe) = slot.recipe() else { return None };
    // Groups only fit if it is known what is in them.
    let Some(Built::Draw(_, Some(layouts))) = builder.get(slot) else { return None };
    let has_lines = matches!(view, View::Boxes | View::Wires);
    if has_lines && !device.features().contains(wgpu::Features::POLYGON_MODE_LINE) {
        renegadelog::once!(Warning, Gpu, "This graphics card cannot draw triangles as lines, so this view stays empty");
        return None;
    }
    let module = |text: &str| device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("view"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let all = module(&slot.program().wgsl);
    let one = module("@fragment fn fragment() -> @location(0) vec4f { return vec4f(1.0); }");
    let attributes = vertex_attributes(slot.program(), recipe.instanced);
    let part = |src_factor, dst_factor| wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
    let adds = if matches!(view, View::Overdraw | View::Boxes) { wgpu::BlendFactor::One } else { wgpu::BlendFactor::Zero };
    let blend = part(wgpu::BlendFactor::Constant, adds);
    let (compare, writes) = match (view, recipe.depth) {
        (View::Draws, Some((Compare::Equal, write, _))) if is_reversed => (Compare::GreaterEqual, write),
        (View::Draws, Some((Compare::Equal, write, _))) => (Compare::LessEqual, write),
        (View::Draws, Some((compare, write, _))) => (compare, write),
        _ => (Compare::Always, false),
    };
    Some(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("view"),
        layout: Some(&layouts::pipeline(device, layouts)),
        vertex: wgpu::VertexState {
            module: &all,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &vertex_buffers(&attributes),
        },
        primitive: wgpu::PrimitiveState {
            front_face: if recipe.state.front_is_clockwise { wgpu::FrontFace::Cw } else { wgpu::FrontFace::Ccw },
            cull_mode: recipe.state.cull.filter(|_| view != View::Boxes).map(|c| match c {
                Cull::Front => wgpu::Face::Front,
                Cull::Back => wgpu::Face::Back,
            }),
            polygon_mode: if has_lines { wgpu::PolygonMode::Line } else { wgpu::PolygonMode::Fill },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: writes,
            depth_compare: host_compare(compare),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &one,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOR,
                blend: Some(wgpu::BlendState { color: blend, alpha: blend }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview: None,
        cache: None,
    }))
}

/// How finished pictures have to be usable.
pub(super) fn picture_usage() -> wgpu::TextureUsages {
    if view() == View::Off { wgpu::TextureUsages::empty() } else { wgpu::TextureUsages::RENDER_ATTACHMENT }
}

fn finisher(device: &wgpu::Device, format: wgpu::TextureFormat, view: View) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::include_wgsl!("views.wgsl"));
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("view"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vertex"), compilation_options: Default::default(), buffers: &[] },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(if view == View::Overdraw { "heat" } else { "over" }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview: None,
        cache: None,
    })
}

impl Again {
    fn record(&self, pass: &mut wgpu::RenderPass, vertices: &sending::Place, indices: &sending::Place, size: [u32; 2], real: [u32; 2]) {
        let [x, y, w, h] = scaled::real_area(self.area, real[0] as f32 / size[0] as f32, real);
        if w == 0 || h == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bound.group, &self.bound.offsets);
        if let Some(samplers) = &self.bound.samplers {
            pass.set_bind_group(1, samplers, &[]);
        }
        pass.set_scissor_rect(x, y, w, h);
        pass.set_blend_constant(self.color);
        match &self.vertices {
            Some(Mesh::Here(at)) => pass.set_vertex_buffer(0, vertices.from(*at)),
            Some(Mesh::Kept(buffer)) => pass.set_vertex_buffer(0, buffer.slice(..)),
            None => {}
        }
        if let Some(rows) = self.rows {
            pass.set_vertex_buffer(self.vertices.is_some() as u32, vertices.from(rows));
        }
        let first = counted::first_index(&self.indices);
        let data = if let Mesh::Kept(buffer) = &self.indices { buffer.slice(..) } else { indices.from(0) };
        pass.set_index_buffer(data, wgpu::IndexFormat::Uint32);
        match &self.counted {
            Some((counts, place)) => pass.draw_indexed_indirect(counts, *place),
            None => pass.draw_indexed(first..first + self.count, 0, 0..self.instances),
        }
    }
}

#[test]
fn neighbors_have_different_colors() {
    let far = |a: wgpu::Color, b: wgpu::Color| (a.r - b.r).abs() + (a.g - b.g).abs() + (a.b - b.b).abs();
    assert!((0..500).all(|i| far(color(i), color(i + 1)) > 0.5));
}

#[test]
fn scenes_can_have_half_of_the_columns() {
    let picture = [1600, 900];
    assert!([[1600, 900], [1280, 720], [640, 720], [960, 544], [1280, 360]].iter().all(|&s| shows_the_scene(s, picture)));
    assert!([[1024, 1024], [512, 256], [2048, 1024]].iter().all(|&s| !shows_the_scene(s, picture)));
}
