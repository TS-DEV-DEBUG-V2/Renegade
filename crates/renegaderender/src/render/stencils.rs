// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/stencils.rs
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

//! Copies of stencils for shaders, which see them as whole numbers. Hosts have no other way to use one as a texture
//! that also fits the shapes programs ask for.

use super::*;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Uint;

const COPY: &str = "
@group(0) @binding(0) var from_stencil: texture_2d<u32>;
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@fragment fn fragment(@builtin(position) at: vec4f) -> @location(0) u32 {
    let all = textureLoad(from_stencil, vec2i(at.xy), 0);
    // DirectX has it in green, and the others in red. What has nothing in it is zero.
    return all.x | all.y;
}
";

/// The copies by the address of their depth buffer, and what makes them once they are needed.
#[derive(Default)]
pub(super) struct Stencils {
    pipeline: Option<wgpu::RenderPipeline>,
    /// With the version of the depth buffer that each one is of.
    copies: HashMap<u64, (u64, Loaded)>,
}

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let source = wgpu::ShaderSource::Wgsl(COPY.into());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("stencil copy"), source });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("stencil copy"),
        layout: None,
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
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(FORMAT.into())],
        }),
        multiview: None,
        cache: None,
    })
}

/// Draws the stencil of one texture into another one.
fn copy(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    from: &wgpu::Texture,
    to: &wgpu::Texture,
) {
    let from = from.create_view(&wgpu::TextureViewDescriptor {
        aspect: wgpu::TextureAspect::StencilOnly,
        ..Default::default()
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("stencil copy"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&from) }],
    });
    let view = to.create_view(&Default::default());
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("stencil copy"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            ops: Default::default(),
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.draw(0..3, 0..1);
}

impl GpuRenderer {
    /// The stencil in the depth buffer at an address, as it is before the draws that wait.
    pub(super) fn stencil_view(&mut self, at: u64, shape: Shape) -> Option<wgpu::TextureView> {
        let surface = &self.depths[&self.depth_at(at)?];
        let (texture, version) = (surface.texture.clone(), surface.version);
        let known = self.stencils.copies.get(&at).is_some_and(|c| c.0 == version && c.1.texture.size() == texture.size());
        if !known {
            let copy = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("stencil"),
                size: texture.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.record(|this, encoder| {
                let device = &this.device;
                let pipeline = this.stencils.pipeline.get_or_insert_with(|| pipeline(device));
                self::copy(device, encoder, pipeline, &texture, &copy);
            });
            self.stencils.copies.insert(at, (version, Loaded::new(copy)));
        }
        self.stencils.copies.get_mut(&at)?.1.view(shape)
    }
}

/// Hosts do not agree on where a stencil is.
#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: wgpu::Extent3d = wgpu::Extent3d { width: 64, height: 4, depth_or_array_layers: 1 };

    fn copied(device: &wgpu::Device, queue: &wgpu::Queue, value: u32) -> Vec<u8> {
        let texture = |format, usage| {
            let usage = usage | wgpu::TextureUsages::RENDER_ATTACHMENT;
            let (dimension, view_formats) = (wgpu::TextureDimension::D2, &[][..]);
            let new = wgpu::TextureDescriptor { label: None, size: SIZE, mip_level_count: 1, sample_count: 1, dimension, format, usage, view_formats };
            device.create_texture(&new)
        };
        let from = texture(wgpu::TextureFormat::Depth32FloatStencil8, wgpu::TextureUsages::TEXTURE_BINDING);
        let to = texture(FORMAT, wgpu::TextureUsages::COPY_SRC);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &from.create_view(&Default::default()),
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.5), store: wgpu::StoreOp::Store }),
                stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(value), store: wgpu::StoreOp::Store }),
            }),
            ..Default::default()
        });
        let pipeline = pipeline(device);
        copy(device, &mut encoder, &pipeline, &from, &to);
        let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 1024, usage, mapped_at_creation: false });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(256), rows_per_image: None };
        encoder.copy_texture_to_buffer(to.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, SIZE);
        queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |done| done.unwrap());
        device.poll(wgpu::Maintain::Wait);
        let all = buffer.slice(..).get_mapped_range();
        all.chunks(256).flat_map(|row| &row[..64]).copied().collect()
    }

    #[test]
    fn stencils_are_copied_on_every_host() {
        for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12] {
            let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: backend, ..Default::default() });
            let Some(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else { continue };
            let required_features = wgpu::Features::DEPTH32FLOAT_STENCIL8;
            if !adapter.features().contains(required_features) {
                continue;
            }
            let wanted = wgpu::DeviceDescriptor { required_features, ..Default::default() };
            let (device, queue) = pollster::block_on(adapter.request_device(&wanted, None)).unwrap();
            assert_eq!(copied(&device, &queue, 0xa5), [0xa5; 256], "{backend:?}");
            // The driver must stay loaded, as other tests use it as well.
            std::mem::forget((instance, adapter, device, queue));
        }
    }
}
