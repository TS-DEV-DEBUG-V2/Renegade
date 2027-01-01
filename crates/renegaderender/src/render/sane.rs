// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/sane.rs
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

//! Looks at numbers of instances that jobs wrote, before draws use them. A job that was left out, or one that read something
//! wrong, can leave billions there. The host's GPU would be busy with those until its driver gives up on it.

/// Makes impossible numbers 0.
pub(super) struct Sane {
    pipeline: wgpu::ComputePipeline,
}

/// As in the shader.
const GROUP: usize = 16;

impl Sane {
    pub fn new(device: &wgpu::Device) -> Sane {
        let module = device.create_shader_module(wgpu::include_wgsl!("sane.wgsl"));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("counts"),
            layout: None,
            module: &module,
            entry_point: None,
            compilation_options: Default::default(),
            cache: None,
        });
        Sane { pipeline }
    }

    /// What does that for a buffer with this many draws.
    pub fn check(&self, device: &wgpu::Device, buffer: &wgpu::Buffer, draws: usize) -> impl FnOnce(&mut wgpu::CommandEncoder) + Send + 'static {
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("counts"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        });
        let (pipeline, groups) = (self.pipeline.clone(), draws.div_ceil(GROUP) as u32);
        move |encoder| {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
    }
}

#[test]
fn impossible_numbers_become_none() {
    use wgpu::util::DeviceExt;
    use wgpu::BufferUsages as Use;
    let Some((device, queue)) = pollster::block_on(super::open()) else { return };
    // Twenty draws with five words each. What is next to the number may be anything.
    let mut words = vec![u32::MAX; 100];
    for (i, draw) in words.chunks_mut(5).enumerate() {
        draw[1] = [0, 7, 1 << 16, (1 << 16) + 1, u32::MAX][i % 5];
    }
    let contents: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let usage = Use::STORAGE | Use::INDIRECT | Use::COPY_SRC;
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &contents, usage });
    let description = wgpu::BufferDescriptor { label: None, size: 400, usage: Use::MAP_READ | Use::COPY_DST, mapped_at_creation: false };
    let result = device.create_buffer(&description);
    let mut encoder = device.create_command_encoder(&Default::default());
    Sane::new(&device).check(&device, &buffer, 20)(&mut encoder);
    encoder.copy_buffer_to_buffer(&buffer, 0, &result, 0, 400);
    queue.submit([encoder.finish()]);
    result.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::Maintain::Wait);
    let now: Vec<u32> = result.slice(..).get_mapped_range().chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
    for (i, draw) in words.chunks_mut(5).enumerate() {
        draw[1] = [0, 7, 1 << 16, 0, 0][i % 5];
    }
    assert_eq!(now, words);
}
