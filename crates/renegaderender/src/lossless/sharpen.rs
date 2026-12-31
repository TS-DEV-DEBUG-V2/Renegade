// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lossless/sharpen.rs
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

//! Makes the motion that the network found exact. This is Renegade's own, and has nothing from the DLL.

use wgpu::util::DeviceExt;

type View = wgpu::TextureView;

const WAY: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Sharpen {
    layout: wgpu::BindGroupLayout,
    refine: wgpu::RenderPipeline,
    agree: wgpu::RenderPipeline,
    calm: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
}

/// What it needs for pictures of a size.
pub struct Room {
    size: [u32; 2],
    found: View,
    calmed: View,
    /// Where the network puts its picture.
    pub made: View,
}

/// How many pixels make one of a picture with 720 rows.
fn unit(size: [u32; 2]) -> f32 {
    (size[1] as f32 / 720.0).max(1.0)
}

impl Room {
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Room {
        let make = |[width, height]: [u32; 2], format, usage| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("sharpen"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        // Every other pixel of a picture with 720 rows, whatever the size is.
        let half = size.map(|v| ((v as f32 / unit(size) / 2.0).round() as u32).max(1));
        let target = wgpu::TextureUsages::RENDER_ATTACHMENT;
        Room {
            size,
            found: make(half, WAY, target),
            calmed: make(half, WAY, target),
            made: make(size, PICTURE, wgpu::TextureUsages::STORAGE_BINDING),
        }
    }
}

impl Sharpen {
    pub fn new(device: &wgpu::Device) -> Sharpen {
        let module = device.create_shader_module(wgpu::include_wgsl!("sharpen.wgsl"));
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("sharpen"), entries: &entries });
        let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sharpen"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&all),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview: None,
                cache: None,
            })
        };
        Sharpen { refine: pipeline("refine", WAY), agree: pipeline("agree", WAY), calm: pipeline("calm", WAY), finish: pipeline("finish", PICTURE), layout }
    }

    /// `ways` are both opinions of the network, whose picture is in the room already. It looked at pictures that are `scale`
    /// times smaller.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        room: &Room,
        sampler: &wgpu::Sampler,
        [before, after]: [&View; 2],
        ways: [&View; 2],
        (time, scale): (f32, f32),
        to: &View,
    ) {
        let numbers = [time, 1.0 / room.size[0] as f32, 1.0 / room.size[1] as f32, scale, unit(room.size), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let contents: Vec<u8> = numbers.into_iter().flat_map(f32::to_le_bytes).collect();
        let usage = wgpu::BufferUsages::UNIFORM;
        let numbers = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("sharpen"), contents: &contents, usage });
        let mut pass = |pipeline: &wgpu::RenderPipeline, [one, other]: [&View; 2], to: &View| {
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: numbers.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ];
            entries.extend((2..).zip([before, after, one, other]).map(|(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            }));
            let layout = &self.layout;
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sharpen"), layout, entries: &entries });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sharpen"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, resolve_target: None, ops: Default::default() })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        };
        pass(&self.refine, ways, &room.found);
        pass(&self.agree, [&room.found, &room.found], &room.calmed);
        pass(&self.calm, [&room.calmed, &room.calmed], &room.found);
        pass(&self.finish, [&room.found, &room.made], to);
    }
}

#[test]
fn the_shader_works_here() {
    let Some((device, _)) = pollster::block_on(crate::open()) else { return };
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    Sharpen::new(&device);
    let error = pollster::block_on(device.pop_error_scope());
    assert!(error.is_none(), "{error:?}");
}

#[test]
fn large_pictures_do_not_need_more_ways() {
    assert_eq!(unit([1280, 720]), 1.0);
    assert_eq!(unit([640, 360]), 1.0);
    assert_eq!(unit([2560, 1440]), 2.0);
}
