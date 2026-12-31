// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/motion.rs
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

//! Finds out how things move from one picture to the next, and shows them on their way. Used by `Frames`.

use wgpu::util::DeviceExt;

const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const WAY: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[derive(Clone, Copy, Default)]
struct Numbers {
    texel: [f32; 2],
    level: f32,
    side: f32,
    time: f32,
    reach: i32,
}

impl Numbers {
    fn bytes(&self) -> Vec<u8> {
        let floats = [self.texel[0], self.texel[1], self.level, self.side, self.time].map(f32::to_bits);
        floats.into_iter().chain([self.reach as u32, 0, 0]).flat_map(u32::to_le_bytes).collect()
    }
}

/// What works for pictures of any size.
pub struct Motion {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    half: wgpu::RenderPipeline,
    search: wgpu::RenderPipeline,
    agree: wgpu::RenderPipeline,
    whole: wgpu::RenderPipeline,
    check: wgpu::RenderPipeline,
    calm: wgpu::RenderPipeline,
    push: wgpu::RenderPipeline,
    between: wgpu::RenderPipeline,
    empty: wgpu::TextureView,
}

/// What is known about two pictures of one size.
pub struct Ways {
    sizes: Vec<[u32; 2]>,
    /// The picture before and the new one in smaller sizes, in turns.
    small: [wgpu::Texture; 2],
    /// For both pictures and every size, as it is found and once neighbours agree.
    found: [Vec<wgpu::TextureView>; 2],
    agreed: [Vec<wgpu::TextureView>; 2],
    checked: [wgpu::TextureView; 2],
    whole: wgpu::TextureView,
    pushed: wgpu::TextureView,
    depth: wgpu::TextureView,
}

fn texture(device: &wgpu::Device, format: wgpu::TextureFormat, [width, height]: [u32; 2], levels: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("motion"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&Default::default())
}

fn level(texture: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { base_mip_level: level, mip_level_count: Some(1), ..Default::default() })
}

impl Ways {
    /// `sizes` are those to compare, each half of the one before. The search ends in the first.
    pub fn new(device: &wgpu::Device, sizes: Vec<[u32; 2]>) -> Ways {
        let one = |format, size| view(&texture(device, format, size, 1));
        let all = || sizes.iter().map(|&s| one(WAY, s)).collect::<Vec<_>>();
        Ways {
            small: [(); 2].map(|_| texture(device, PICTURE, sizes[0], sizes.len() as u32)),
            found: [all(), all()],
            agreed: [all(), all()],
            checked: [(); 2].map(|_| one(WAY, sizes[0])),
            whole: one(WAY, [1, 1]),
            pushed: one(WAY, sizes[0]),
            depth: one(DEPTH, sizes[0]),
            sizes,
        }
    }

    fn numbers(&self, i: usize) -> Numbers {
        Numbers { texel: self.sizes[i].map(|v| 1.0 / v as f32), level: i as f32, ..Default::default() }
    }
}

impl Motion {
    pub fn new(device: &wgpu::Device) -> Motion {
        let module = device.create_shader_module(wgpu::include_wgsl!("motion.wgsl"));
        let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let uniform = wgpu::BufferBindingType::Uniform;
        let mut entries = vec![
            entry(0, wgpu::BindingType::Buffer { ty: uniform, has_dynamic_offset: false, min_binding_size: None }),
            entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ];
        let picture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        entries.extend((2..6).map(|binding| entry(binding, picture)));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("motion"), entries: &entries });
        let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("motion"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |vertex, fragment, format: wgpu::TextureFormat, depth: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&all),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: depth,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview: None,
                cache: None,
            })
        };
        let depth = wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: Default::default(),
            bias: Default::default(),
        };
        let linear = wgpu::FilterMode::Linear;
        Motion {
            half: pipeline("vertex", "half", PICTURE, None),
            search: pipeline("vertex", "search", WAY, None),
            agree: pipeline("vertex", "agree", WAY, None),
            whole: pipeline("vertex", "whole", WAY, None),
            check: pipeline("vertex", "check", WAY, None),
            calm: pipeline("vertex", "calm", WAY, None),
            push: pipeline("push", "pushed", WAY, Some(depth)),
            between: pipeline("vertex", "between", PICTURE, None),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: linear,
                min_filter: linear,
                mipmap_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            }),
            empty: view(&texture(device, WAY, [1, 1], 1)),
            layout,
        }
    }

    fn group(&self, device: &wgpu::Device, numbers: Numbers, from: [&wgpu::TextureView; 4]) -> wgpu::BindGroup {
        let (contents, usage) = (&numbers.bytes(), wgpu::BufferUsages::UNIFORM);
        let numbers = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("motion"), contents, usage });
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: numbers.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ];
        entries.extend((2..).zip(from).map(|(binding, view)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        }));
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("motion"), layout: &self.layout, entries: &entries })
    }

    fn pass(
        &self,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        pipeline: &wgpu::RenderPipeline,
        numbers: Numbers,
        from: [&wgpu::TextureView; 4],
        to: &wgpu::TextureView,
    ) {
        let group = self.group(device, numbers, from);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("motion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, resolve_target: None, ops: Default::default() })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Makes the smaller sizes of a new picture, which is the one with this number.
    pub fn take(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, ways: &Ways, picture: &wgpu::TextureView, new: usize) {
        let (small, empty) = (&ways.small[new], &self.empty);
        let mut from = picture.clone();
        for i in 0..small.mip_level_count() {
            let to = level(small, i);
            self.pass((device, encoder), &self.half, Numbers::default(), [&from, empty, empty, empty], &to);
            from = to;
        }
    }

    /// Finds out how things moved to the new picture.
    pub fn follow(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, ways: &Ways, new: usize) {
        const REACH: i32 = 4;
        let empty = &self.empty;
        let [before, after] = [1 - new, new].map(|i| view(&ways.small[i]));
        let last = ways.sizes.len() - 1;
        for side in 0..2 {
            let (found, agreed) = (&ways.found[side], &ways.agreed[side]);
            for i in (0..=last).rev() {
                let numbers = Numbers { side: side as f32, ..ways.numbers(i) };
                let (coarser, reach) = if i == last { (empty, REACH) } else { (&agreed[i + 1], 0) };
                let first = Numbers { reach, ..numbers };
                self.pass((device, encoder), &self.search, first, [&before, &after, coarser, empty], &found[i]);
                self.pass((device, encoder), &self.agree, numbers, [&before, &after, &found[i], empty], &agreed[i]);
            }
        }
        // What was found in the largest size is not needed any more, so there is room for what comes between.
        let calm = |encoder: &mut wgpu::CommandEncoder, from, to| {
            self.pass((device, encoder), &self.calm, ways.numbers(0), [empty, empty, from, empty], to);
        };
        for side in 0..2 {
            calm(encoder, &ways.agreed[side][0], &ways.found[side][0]);
        }
        for side in 0..2 {
            let numbers = Numbers { side: side as f32, ..ways.numbers(0) };
            let from = [&before, &after, &ways.found[side][0], &ways.found[1 - side][0]];
            self.pass((device, encoder), &self.check, numbers, from, &ways.agreed[side][0]);
            calm(encoder, &ways.agreed[side][0], &ways.checked[side]);
        }
        let numbers = ways.numbers(last.min(2));
        self.pass((device, encoder), &self.whole, numbers, [&before, &after, &ways.checked[0], empty], &ways.whole);
    }

    /// Shows everything where it is at this time, from 0, the picture before, to 1, the new one.
    pub fn show(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        ways: &Ways,
        [before, after]: [&wgpu::TextureView; 2],
        time: f32,
        to: &wgpu::TextureView,
    ) {
        let (empty, numbers) = (&self.empty, Numbers { time, ..ways.numbers(0) });
        let groups = [0, 1].map(|side| {
            let numbers = Numbers { side: side as f32, ..numbers };
            self.group(device, numbers, [empty, empty, &ways.checked[side], &ways.whole])
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("motion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &ways.pushed,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &ways.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.push);
        let [width, height] = ways.sizes[0];
        for group in &groups {
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..width * height * 6, 0..1);
        }
        drop(pass);
        let numbers = Numbers { level: 0.0, ..numbers };
        self.pass((device, encoder), &self.between, numbers, [before, after, &ways.pushed, &ways.whole], to);
    }
}
