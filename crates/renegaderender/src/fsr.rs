// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/fsr.rs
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

//! The second part of AMD's Super Resolution: the picture is first made as large as the window on a texture of its own, and
//! then sharpened on its way to the screen.

use std::sync::{Mutex, PoisonError};

use wgpu::util::DeviceExt;

use crate::colors::Colors;

/// What stays between two pictures.
struct Between {
    size: [u32; 2],
    percent: u32,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

pub(crate) struct Sharpener {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// The first part changed the colors already.
    colors: wgpu::Buffer,
    between: Mutex<Option<Between>>,
}

/// How much of what is possible, as AMD counts it: every step down is half as much, and there are two.
fn strength(percent: u32) -> f32 {
    const STEPS: f32 = 2.0;
    (-STEPS * (1.0 - percent.min(100) as f32 / 100.0)).exp2()
}

impl Sharpener {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        pipeline: wgpu::RenderPipeline,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Sharpener {
        let colors = Colors::default().buffer(device);
        let (device, layout, sampler) = (device.clone(), layout.clone(), sampler.clone());
        Sharpener { colors, device, format, pipeline, layout, sampler, between: Mutex::new(None) }
    }

    /// Draws a picture of this size by `enlarge`, and sharpens it by `finish`, which gets the pipeline and its resources.
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        percent: u32,
        enlarge: impl FnOnce(&mut wgpu::RenderPass),
        finish: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::RenderPipeline, &wgpu::BindGroup),
    ) {
        let mut between = self.between.lock().unwrap_or_else(PoisonError::into_inner);
        if !between.as_ref().is_some_and(|b| (b.size, b.percent) == (size, percent)) {
            *between = Some(self.make(size, percent));
        }
        let Some(between) = &*between else { return };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("enlarge"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &between.view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        enlarge(&mut pass);
        drop(pass);
        finish(encoder, &self.pipeline, &between.group);
    }

    fn make(&self, size: [u32; 2], percent: u32) -> Between {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("enlarged"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let contents: Vec<u8> = [strength(percent), 0.0, 0.0, 0.0].iter().flat_map(|v: &f32| v.to_le_bytes()).collect();
        let usage = wgpu::BufferUsages::UNIFORM;
        let part = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("sharpness"), contents: &contents, usage });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sharpen"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: part.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.colors.as_entire_binding() },
            ],
        });
        Between { size, percent, view, group }
    }
}

#[test]
fn strength_goes_from_a_quarter_to_all() {
    assert_eq!([0, 50, 100, 200].map(strength), [0.25, 0.5, 1.0, 1.0]);
}
