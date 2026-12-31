// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lossless/steps.rs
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

//! Runs the shaders one after the other.

use wgpu::util::DeviceExt;

use super::sharpen::{Room, Sharpen};
use super::{Shader, Shaders};

struct Step {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    group: [u32; 3],
    constants: bool,
    samplers: u32,
}

pub struct Lossless {
    sharpen: Sharpen,
    sampler: wgpu::Sampler,
    sizes: Step,
    mix: Step,
    compare: Step,
    features: Vec<Step>,
    still: Vec<Step>,
    way: Vec<Step>,
    other: Vec<Step>,
    trust: Vec<Step>,
}

/// One run of a step.
struct Job {
    group: wgpu::BindGroup,
    count: [u32; 2],
}

type View = wgpu::TextureView;

/// Pictures in a row that are looked at.
const ROW: usize = 3;
/// How many sizes there are, and for how many of them there is a second opinion.
const SIZES: usize = 7;
const FINE: usize = 3;
/// Places in the buffer for the constants are that far apart.
const APART: u64 = 256;

/// Everything that depends on the size of the pictures.
pub struct Levels {
    /// What the network looks at, and the size of the pictures.
    size: [u32; 2],
    whole: [u32; 2],
    room: Room,
    /// The brightness in all sizes.
    bright: Vec<View>,
    /// For each of the last pictures, which is overwritten by the fourth one after it.
    take: Vec<Vec<Job>>,
    /// The first step of what stands still, for a second picture that has only one before it.
    second: Vec<Job>,
    show: Vec<Vec<Job>>,
    /// Both ways, and which one to believe.
    result: [View; 3],
    constants: wgpu::Buffer,
    new: usize,
    count: u32,
}

/// Which of the constants a job gets: whether it is the smallest size, and the smallest with a second opinion.
#[derive(Clone, Copy)]
enum First {
    Neither,
    Way,
    Trust,
}

impl Lossless {
    /// Compiles the shaders, which come from a file and so could be anything.
    pub fn new(device: &wgpu::Device, shaders: &Shaders) -> Result<Lossless, String> {
        // Only what comes from the file can be wrong.
        let sharpen = Sharpen::new(device);
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let one = |shader: &Shader| step(device, shader);
        let all = |all: &[Shader]| all.iter().map(one).collect::<Vec<_>>();
        let linear = wgpu::FilterMode::Linear;
        let made = Lossless {
            sharpen,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: linear, min_filter: linear, ..Default::default() }),
            sizes: one(&shaders.sizes),
            mix: one(&shaders.mix),
            compare: one(&shaders.compare),
            features: all(&shaders.features),
            still: all(&shaders.still),
            way: all(&shaders.way),
            other: all(&shaders.other),
            trust: all(&shaders.trust),
        };
        match pollster::block_on(device.pop_error_scope()) {
            None => Ok(made),
            Some(error) => {
                renegadelog::debug!(Gpu, "Lossless.dll: {error}");
                Err("The shaders of this Lossless.dll do not work here".into())
            }
        }
    }

    fn job(&self, device: &wgpu::Device, step: &Step, buffer: (&wgpu::Buffer, First), from: &[&View], to: &[&View], size: [u32; 2]) -> Job {
        let mut entries = Vec::new();
        if step.constants {
            let resource = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: buffer.0,
                offset: buffer.1 as u64 * APART,
                size: wgpu::BufferSize::new(APART),
            });
            entries.push(wgpu::BindGroupEntry { binding: 0, resource });
        }
        let sampler = |i| wgpu::BindGroupEntry { binding: 1 + i, resource: wgpu::BindingResource::Sampler(&self.sampler) };
        entries.extend((0..step.samplers).map(sampler));
        let view = |(view, binding)| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
        entries.extend(from.iter().copied().zip(16..).map(view));
        entries.extend(to.iter().copied().zip(32..).map(view));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("lossless"), layout: &step.layout, entries: &entries });
        Job { group, count: [size[0].div_ceil(step.group[0]), size[1].div_ceil(step.group[1])] }
    }

    /// Makes room for pictures of a size.
    pub fn prepare(&self, device: &wgpu::Device, whole: [u32; 2]) -> Levels {
        let size = whole.map(|v| ((v as f32 / scale(whole)).round() as u32).max(1));
        const NEAR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
        const FAR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
        let make = |[width, height]: [u32; 2], format| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("lossless"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let near = |size, count: usize| (0..count).map(|_| make(size, NEAR)).collect::<Vec<_>>();
        let half = |size: [u32; 2]| size.map(|v| v.div_ceil(2));
        let constants = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lossless"),
            size: APART * 3,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let plain = (&constants, First::Neither);
        let refs = |all: &[View]| all.iter().cloned().collect::<Vec<_>>();
        let bright: Vec<_> = (0..SIZES).map(|i| make(size.map(|v| (v >> i).max(1)), NEAR)).collect();
        let small: Vec<_> = (0..SIZES).map(|i| half(half(size.map(|v| (v >> i).max(1))))).collect();
        // Features of each picture of the row, for each size.
        let features: Vec<Vec<Vec<View>>> = (0..ROW).map(|_| small.iter().map(|&s| near(s, 4)).collect()).collect();
        let still: Vec<_> = (0..SIZES - 1).map(|i| make(small[0].map(|v| (v >> i).max(1)), NEAR)).collect();
        let run = |jobs: &mut Vec<Job>, step: &Step, buffer, from: &[View], to: &[View], size| {
            let (from, to): (Vec<_>, Vec<_>) = (from.iter().collect(), to.iter().collect());
            jobs.push(self.job(device, step, buffer, &from, &to, size));
        };

        let mut take = Vec::new();
        let mut second = Vec::new();
        let holds: Vec<_> = (0..SIZES)
            .map(|i| {
                let middle = half(size.map(|v| (v >> i).max(1)));
                (middle, near(middle, 2), near(middle, 2), near(small[i], 4))
            })
            .collect();
        let looks = [near(small[0], 2), near(small[0], 2)];
        for new in 0..ROW {
            let mut jobs = Vec::new();
            for (i, (middle, a, b, c)) in holds.iter().enumerate() {
                run(&mut jobs, &self.features[0], plain, &bright[i..i + 1], a, *middle);
                run(&mut jobs, &self.features[1], plain, a, b, *middle);
                run(&mut jobs, &self.features[2], plain, b, c, small[i]);
                run(&mut jobs, &self.features[3], plain, c, &features[new][i], small[i]);
            }
            let row = |older: usize, before: usize| {
                let mut all = refs(&features[older][0]);
                all.extend(refs(&features[before][0]));
                all.extend(refs(&features[new][0]));
                all
            };
            let before = (new + ROW - 1) % ROW;
            run(&mut second, &self.still[0], plain, &row(before, before), &looks[0], small[0]);
            run(&mut jobs, &self.still[0], plain, &row((new + 1) % ROW, before), &looks[0], small[0]);
            for i in 1..4 {
                run(&mut jobs, &self.still[i], plain, &looks[(i + 1) % 2], &looks[i % 2], small[0]);
            }
            run(&mut jobs, &self.still[4], plain, &looks[1], &still, small[0]);
            take.push(jobs);
        }

        let ways: Vec<_> = small.iter().map(|&s| make(s, FAR)).collect();
        let others: Vec<_> = small[..FINE].iter().map(|&s| make(s, FAR)).collect();
        let trusts: Vec<_> = small[..FINE].iter().map(|&s| make(s, FAR)).collect();
        let holds: Vec<_> = small.iter().map(|&s| (near(s, 3), near(s, 4), near(s, 4))).collect();
        let mut show = Vec::new();
        for new in 0..ROW {
            let before = (new + ROW - 1) % ROW;
            let mut jobs = Vec::new();
            for i in (0..SIZES).rev() {
                let (compared, a, b) = &holds[i];
                let coarse = (i + 1).min(SIZES - 1);
                let is_first = i == SIZES - 1;
                // Something has to be bound even where nothing is read. It must not be what is written.
                let from = if is_first { &ways[0] } else { &ways[coarse] };
                let buffer = (&constants, if is_first { First::Way } else { First::Neither });
                let mut pair = refs(&features[before][i]);
                pair.extend(refs(&features[new][i]));
                pair.push(from.clone());
                run(&mut jobs, &self.compare, buffer, &pair, compared, small[i]);
                // Both opinions start with the same comparison.
                let mut opinion = |steps: &[Step], to: &View| {
                    run(&mut jobs, &steps[0], plain, compared, a, small[i]);
                    run(&mut jobs, &steps[1], plain, a, b, small[i]);
                    run(&mut jobs, &steps[2], plain, b, a, small[i]);
                    let mut last = refs(a);
                    last.extend([from.clone(), still[i.min(SIZES - 2)].clone()]);
                    run(&mut jobs, &steps[3], buffer, &last, std::slice::from_ref(to), small[i]);
                };
                opinion(&self.way, &ways[i]);
                if i >= FINE {
                    continue;
                }
                let is_first = i == FINE - 1;
                opinion(&self.other, &others[i]);
                let first = if is_first { First::Trust } else { First::Neither };
                let buffer = (&constants, first);
                let mut all = refs(&features[before][i]);
                all.extend(refs(&features[new][i]));
                all.push(ways[coarse].clone());
                all.push(if is_first { ways[coarse].clone() } else { others[coarse].clone() });
                run(&mut jobs, &self.trust[0], buffer, &all, &a[..2], small[i]);
                run(&mut jobs, &self.trust[1], plain, &a[..2], &b[..2], small[i]);
                run(&mut jobs, &self.trust[2], plain, &b[..2], &a[..2], small[i]);
                run(&mut jobs, &self.trust[3], plain, &a[..2], &b[..2], small[i]);
                let mut last = refs(&b[..2]);
                last.push(if is_first { ways[coarse].clone() } else { trusts[coarse].clone() });
                run(&mut jobs, &self.trust[4], buffer, &last, &trusts[i..i + 1], small[i]);
            }
            show.push(jobs);
        }
        let result = [ways[0].clone(), others[0].clone(), trusts[0].clone()];
        Levels { size, whole, room: Room::new(device, whole), bright, take, second, show, result, constants, new: 0, count: 0 }
    }

    fn numbers(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, levels: &Levels, time: f32) {
        let mut contents = vec![0u32; (APART / 4 * 3) as usize];
        for (i, words) in contents.chunks_exact_mut((APART / 4) as usize).enumerate() {
            words[2] = (i == First::Way as usize) as u32;
            words[3] = (i == First::Trust as usize) as u32;
            words[6] = scale(levels.whole).to_bits();
            words[7] = time.to_bits();
            // From where on something stands still. Two pictures are not enough to tell, so then nothing does.
            words[8] = if levels.count < ROW as u32 { 2f32 } else { 0.5 }.to_bits();
        }
        let contents: Vec<u8> = contents.into_iter().flat_map(u32::to_le_bytes).collect();
        let usage = wgpu::BufferUsages::COPY_SRC;
        let from = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("lossless"), contents: &contents, usage });
        encoder.copy_buffer_to_buffer(&from, 0, &levels.constants, 0, APART * 3);
    }

    /// Takes a new picture.
    pub fn take(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, levels: &mut Levels, picture: &View) {
        levels.new = (levels.new + 1) % ROW;
        levels.count = (levels.count + 1).min(ROW as u32);
        self.numbers(device, encoder, levels, 0.5);
        // Each run writes two rows and columns of the first size.
        let to: Vec<_> = levels.bright.iter().collect();
        let size = levels.size.map(|v| v.div_ceil(2));
        let first = self.job(device, &self.sizes, (&levels.constants, First::Neither), &[picture], &to, size);
        let mut pass = encoder.begin_compute_pass(&Default::default());
        run(&mut pass, &self.sizes, &first);
        let steps = (0..SIZES).flat_map(|_| &self.features).chain(&self.still);
        for (i, (step, job)) in steps.zip(&levels.take[levels.new]).enumerate() {
            let is_second = i == SIZES * self.features.len() && levels.count < ROW as u32;
            run(&mut pass, step, if is_second { &levels.second[levels.new] } else { job });
        }
    }

    /// Makes the picture at a time from 0 to 1.
    pub fn show(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, levels: &Levels, pictures: [&View; 2], time: f32, to: &View) {
        self.numbers(device, encoder, levels, time);
        let [way, other, trust] = &levels.result;
        let from = [pictures[0], pictures[1], way, other, trust];
        let last = self.job(device, &self.mix, (&levels.constants, First::Neither), &from, &[&levels.room.made], levels.whole);
        let mut pass = encoder.begin_compute_pass(&Default::default());
        let mut jobs = levels.show[levels.new].iter();
        for i in (0..SIZES).rev() {
            let own = std::iter::once(&self.compare).chain(&self.way);
            let more = self.other.iter().chain(&self.trust);
            let count = if i < FINE { usize::MAX } else { 0 };
            own.chain(more.take(count)).zip(&mut jobs).for_each(|(step, job)| run(&mut pass, step, job));
        }
        run(&mut pass, &self.mix, &last);
        drop(pass);
        self.sharpen.run(device, encoder, &levels.room, &self.sampler, pictures, [way, other], (time, scale(levels.whole)), to);
    }
}

/// How much smaller the pictures for the network are. More rows only take time, as what it finds is made exact later.
fn scale(size: [u32; 2]) -> f32 {
    const ROWS: f32 = 540.0;
    (size[1] as f32 / ROWS).max(1.0)
}

fn run(pass: &mut wgpu::ComputePass, step: &Step, job: &Job) {
    pass.set_pipeline(&step.pipeline);
    pass.set_bind_group(0, &job.group, &[]);
    pass.dispatch_workgroups(job.count[0], job.count[1], 1);
}

fn step(device: &wgpu::Device, shader: &Shader) -> Step {
    let needs = &shader.needs;
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty, count: None };
    let mut entries = Vec::new();
    if needs.constants != 0 {
        let ty = wgpu::BufferBindingType::Uniform;
        entries.push(entry(0, wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }));
    }
    entries.extend((0..needs.samplers).map(|i| entry(1 + i, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering))));
    let view_dimension = wgpu::TextureViewDimension::D2;
    entries.extend((0..needs.textures).map(|i| {
        let sample_type = wgpu::TextureSampleType::Float { filterable: true };
        entry(16 + i, wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false })
    }));
    let format = if shader.far { wgpu::TextureFormat::Rgba16Float } else { wgpu::TextureFormat::Rgba8Unorm };
    entries.extend((0..needs.images).map(|i| {
        entry(32 + i, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format, view_dimension })
    }));
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("lossless"), entries: &entries });
    let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("lossless"),
        bind_group_layouts: &[&layout],
        push_constant_ranges: &[],
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("lossless"),
        source: wgpu::ShaderSource::Wgsl(shader.code.as_str().into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("lossless"),
        layout: Some(&all),
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    Step { pipeline, layout, group: needs.group, constants: needs.constants != 0, samplers: needs.samplers }
}
