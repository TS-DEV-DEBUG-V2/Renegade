// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/rife.rs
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

//! Makes pictures with RIFE, a neural network that was trained to find how things move and what covers what. This is
//! version 4.6 by hzwer and others, whose code and weights have the MIT license, written anew for WebGPU.
//!
//! The network looks at small copies of both pictures. What it finds then moves the pixels of the whole ones.

mod many;
mod model;

use wgpu::util::DeviceExt;

use model::{Layer, BLOCKS};

/// Numbers in a pixel for each picture that a block makes: four of the way, one of the mask, and one that nobody uses.
const FOUND: u32 = 6;

struct Pipelines {
    shrink: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    input: wgpu::ComputePipeline,
    update: wgpu::ComputePipeline,
}

/// One step of the network with its weights.
struct Step {
    pipeline: wgpu::ComputePipeline,
    weights: wgpu::Buffer,
    bias: wgpu::Buffer,
    layer: Layer,
}

pub struct Rife {
    pipelines: Pipelines,
    sampler: wgpu::Sampler,
    /// The steps of each block.
    blocks: Vec<Vec<Step>>,
}

/// A step that is ready to run.
struct Job {
    group: wgpu::BindGroup,
    count: [u32; 3],
}

/// Everything that has the size of the picture.
pub struct Seen {
    size: [u32; 2],
    small: [wgpu::TextureView; 2],
    numbers: wgpu::Buffer,
    /// For each new picture, what a block sees. The rest does not depend on it.
    inputs: [Vec<Job>; 2],
    steps: Vec<Vec<Job>>,
    updates: Vec<Job>,
    way: wgpu::Buffer,
    mask: wgpu::Buffer,
}

/// The size that the network works with, in steps of 32, which it needs.
fn small_size([width, height]: [u32; 2]) -> [u32; 2] {
    const ROWS: u32 = 352;
    const STEP: u32 = 32;
    let rows = height.next_multiple_of(STEP).min(ROWS);
    let columns = (width as f32 * rows as f32 / height as f32 / STEP as f32).round() as u32 * STEP;
    [columns.clamp(STEP, 1024), rows]
}

fn bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn module(device: &wgpu::Device, label: &str, code: &str) -> wgpu::ShaderModule {
    let desc = wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(code.to_owned().into()) };
    // SAFETY: These shaders are part of this program, and all their places lie inside of buffers that are made for them here.
    // Checking each of them would cost a large part of the speed.
    unsafe { device.create_shader_module_trusted(desc, wgpu::ShaderRuntimeChecks::unchecked()) }
}

fn compute(device: &wgpu::Device, module: &wgpu::ShaderModule) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("rife"),
        layout: None,
        module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn render(device: &wgpu::Device, module: &wgpu::ShaderModule, entry: &str) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rife"),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        multiview: None,
        cache: None,
    })
}

fn group(device: &wgpu::Device, layout: wgpu::BindGroupLayout, all: &[wgpu::BindingResource]) -> wgpu::BindGroup {
    let entries: Vec<_> =
        all.iter().zip(0..).map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource: resource.clone() }).collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("rife"), layout: &layout, entries: &entries })
}

fn draw(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, to: &wgpu::TextureView) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("rife"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, resolve_target: None, ops: Default::default() })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, &[]);
    pass.draw(0..3, 0..1);
}

impl Rife {
    pub fn new(device: &wgpu::Device) -> Rife {
        let pictures = module(device, "rife pictures", include_str!("rife/pictures.wgsl"));
        let buffer = |contents: &[f32]| {
            let contents: Vec<u8> = contents.iter().flat_map(|v| v.to_le_bytes()).collect();
            let usage = wgpu::BufferUsages::STORAGE;
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rife weights"), contents: &contents, usage })
        };
        // The steps in the middle of a block are all alike.
        let mut known: Vec<(Layer, wgpu::ComputePipeline)> = Vec::new();
        let mut many = |layer: Layer| match known.iter().find(|k| k.0 == layer) {
            Some(known) => known.1.clone(),
            None => {
                let new = compute(device, &module(device, "rife step", &many::shader(layer)));
                known.push((layer, new.clone()));
                new
            }
        };
        let mut step = |(layer, weights, bias): (Layer, Vec<f32>, Vec<f32>)| {
            let pipeline = many(layer);
            Step { pipeline, weights: buffer(&weights), bias: buffer(&bias), layer }
        };
        let blocks = model::read().into_iter().map(|block| block.into_iter().map(&mut step).collect()).collect();
        let linear = wgpu::FilterMode::Linear;
        Rife {
            pipelines: Pipelines {
                shrink: render(device, &pictures, "shrink"),
                blend: render(device, &pictures, "blend"),
                input: compute(device, &module(device, "rife input", include_str!("rife/input.wgsl"))),
                update: compute(device, &module(device, "rife update", include_str!("rife/update.wgsl"))),
            },
            sampler: device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: linear, min_filter: linear, ..Default::default() }),
            blocks,
        }
    }

    /// Makes room for pictures of a size.
    pub fn prepare(&self, device: &wgpu::Device, size: [u32; 2]) -> Seen {
        let [width, height] = small_size(size);
        let small = [(); 2].map(|_| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("rife small"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        });
        let buffer = |floats: u32, more: wgpu::BufferUsages| {
            let usage = wgpu::BufferUsages::STORAGE | more;
            device.create_buffer(&wgpu::BufferDescriptor { label: Some("rife"), size: floats as u64 * 4, usage, mapped_at_creation: false })
        };
        let none = wgpu::BufferUsages::empty();
        let pixels = width * height;
        let (way, mask) = (buffer(pixels * 4, none), buffer(pixels, none));
        // The most that any step needs is what the first one of the last block makes.
        let mut most = 0;
        for (block, steps) in BLOCKS.iter().zip(&self.blocks) {
            let mut at = pixels / (block.scale * block.scale);
            for step in steps {
                most = most.max(at * step.layer.from.next_multiple_of(4));
                at = if step.layer.grows { at * 4 } else { at / (step.layer.stride * step.layer.stride) };
                most = most.max(at * step.layer.to.next_multiple_of(4));
            }
        }
        let hold = [buffer(most, none), buffer(most, none)];
        // Written before each run: the size, and the time between both pictures.
        let numbers = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rife"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform = |values: &[u32]| {
            let usage = wgpu::BufferUsages::UNIFORM;
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rife"), contents: &bytes(values), usage })
        };
        let count = |[w, h]: [u32; 2], groups: u32| [w.div_ceil(8), h.div_ceil(8), groups];
        let (mut inputs, mut steps, mut updates) = ([Vec::new(), Vec::new()], Vec::new(), Vec::new());
        for (i, (block, all)) in BLOCKS.iter().zip(&self.blocks).enumerate() {
            let mut size = [width / block.scale, height / block.scale];
            let is_first = (i == 0) as u32;
            let what = uniform(&[block.scale, is_first, all[0].layer.from.div_ceil(4), 0]);
            for (new, jobs) in inputs.iter_mut().enumerate() {
                let view = |i: usize| wgpu::BindingResource::TextureView(&small[i]);
                let all = [
                    numbers.as_entire_binding(), what.as_entire_binding(), wgpu::BindingResource::Sampler(&self.sampler),
                    view(1 - new), view(new), way.as_entire_binding(), mask.as_entire_binding(), hold[0].as_entire_binding(),
                ];
                let group = group(device, self.pipelines.input.get_bind_group_layout(0), &all);
                jobs.push(Job { group, count: count(size, 1) });
            }
            let mut from = 0;
            let mut jobs = Vec::new();
            for step in all {
                let to = if step.layer.grows { size.map(|v| v * 2) } else { size.map(|v| v / step.layer.stride) };
                let sizes = uniform(&[size[0], size[1], to[0], to[1]]);
                let resources = [
                    sizes.as_entire_binding(), hold[from].as_entire_binding(), hold[1 - from].as_entire_binding(),
                    step.weights.as_entire_binding(), step.bias.as_entire_binding(),
                ];
                let group = group(device, step.pipeline.get_bind_group_layout(0), &resources);
                let count = many::count(step.layer, size);
                jobs.push(Job { group, count });
                (size, from) = (to, 1 - from);
            }
            steps.push(jobs);
            let resources = [
                numbers.as_entire_binding(), what.as_entire_binding(), hold[from].as_entire_binding(), way.as_entire_binding(),
                mask.as_entire_binding(),
            ];
            let group = group(device, self.pipelines.update.get_bind_group_layout(0), &resources);
            updates.push(Job { group, count: count([width, height], 1) });
        }
        Seen { size: [width, height], small, numbers, inputs, steps, updates, way, mask }
    }

    /// Takes a new picture.
    pub fn take(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, seen: &Seen, picture: &wgpu::TextureView, new: usize) {
        let all = [wgpu::BindingResource::Sampler(&self.sampler), wgpu::BindingResource::TextureView(picture)];
        let group = group(device, self.pipelines.shrink.get_bind_group_layout(0), &all);
        draw(encoder, &self.pipelines.shrink, &group, &seen.small[new]);
    }

    /// Makes the picture at a time from 0 to 1. `pictures` are the one before and the new one, which has the number `new`.
    pub fn show(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        seen: &Seen,
        (pictures, new): ([&wgpu::TextureView; 2], usize),
        time: f32,
        to: &wgpu::TextureView,
    ) {
        let contents = &bytes(&[seen.size[0], seen.size[1], time.to_bits(), 0]);
        let usage = wgpu::BufferUsages::COPY_SRC;
        let numbers = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("rife"), contents, usage });
        encoder.copy_buffer_to_buffer(&numbers, 0, &seen.numbers, 0, 16);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            let mut run = |pipeline: &wgpu::ComputePipeline, job: &Job| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &job.group, &[]);
                pass.dispatch_workgroups(job.count[0], job.count[1], job.count[2]);
            };
            for (i, block) in self.blocks.iter().enumerate() {
                run(&self.pipelines.input, &seen.inputs[new][i]);
                block.iter().zip(&seen.steps[i]).for_each(|(step, job)| run(&step.pipeline, job));
                run(&self.pipelines.update, &seen.updates[i]);
            }
        }
        let all = [
            wgpu::BindingResource::Sampler(&self.sampler),
            wgpu::BindingResource::TextureView(pictures[0]),
            wgpu::BindingResource::TextureView(pictures[1]),
            seen.numbers.as_entire_binding(),
            seen.way.as_entire_binding(),
            seen.mask.as_entire_binding(),
        ];
        // The other picture of `shrink` and those of `blend` have the same places.
        let group = group(device, self.pipelines.blend.get_bind_group_layout(0), &all);
        draw(encoder, &self.pipelines.blend, &group, to);
    }
}

#[test]
fn sizes_fit_the_network() {
    assert_eq!(small_size([1280, 720]), [640, 352]);
    assert_eq!(small_size([3840, 2160]), [640, 352]);
    assert_eq!(small_size([320, 192]), [320, 192]);
    assert_eq!(small_size([10, 700]), [32, 352]);
}

/// Tells what each step costs: `cargo test -p renegaderender costs -- --ignored --nocapture`.
#[test]
#[ignore = "only measures"]
fn costs() {
    let (device, queue) = pollster::block_on(crate::open()).expect("a GPU");
    let rife = Rife::new(&device);
    let seen = rife.prepare(&device, [1280, 720]);
    let measure = |pipeline: &wgpu::ComputePipeline, job: &Job| {
        const TIMES: u32 = 40;
        let mut best = f32::MAX;
        for _ in 0..4 {
            let start = std::time::Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &job.group, &[]);
            (0..TIMES).for_each(|_| pass.dispatch_workgroups(job.count[0], job.count[1], job.count[2]));
            drop(pass);
            queue.submit([encoder.finish()]);
            device.poll(wgpu::Maintain::Wait);
            best = best.min(start.elapsed().as_secs_f32() * 1000.0 / TIMES as f32);
        }
        best
    };
    for (i, block) in rife.blocks.iter().enumerate() {
        let input = measure(&rife.pipelines.input, &seen.inputs[0][i]);
        let steps: Vec<f32> = block.iter().zip(&seen.steps[i]).map(|(s, j)| measure(&s.pipeline, j)).collect();
        let update = measure(&rife.pipelines.update, &seen.updates[i]);
        let all = input + steps.iter().sum::<f32>() + update;
        let shown: Vec<String> = steps.iter().map(|v| format!("{v:.2}")).collect();
        println!("block {i}: {all:.1} ms = {input:.2} | {} | {update:.2}", shown.join(" "));
    }
}
