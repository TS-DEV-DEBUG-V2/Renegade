// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/scene.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! The light behind the launcher. It stands still unless something happens, and then costs nothing.

use renegaderender::wgpu;
use wgpu::util::DeviceExt;

pub struct Scene {
    pipeline: wgpu::RenderPipeline,
    state: State,
}

/// How the light looks now.
#[derive(Clone, Copy)]
pub struct State {
    time: f32,
    /// How fast it still moves.
    energy: f32,
    pub reveal: f32,
    color: [f32; 3],
    wanted: [f32; 3],
    wave: [f32; 4],
    /// Something changed that has not been drawn.
    changed: bool,
}

/// The color that Renegade has by itself.
pub const RED: [f32; 3] = [0.92, 0.10, 0.20];

impl State {
    pub fn new() -> State {
        State { time: 20.0, energy: 0.0, reveal: 0.0, color: RED, wanted: RED, wave: [0.0, 0.0, 10.0, 0.0], changed: true }
    }

    /// Changes to another color, and moves for a moment.
    pub fn light(&mut self, color: [f32; 3]) {
        (self.wanted, self.changed) = (color, true);
        self.energy = self.energy.max(1.0);
    }

    pub fn wave(&mut self, x: f32, y: f32, strength: f32) {
        self.wave = [x, y, 0.0, strength];
        self.energy = self.energy.max(1.6);
    }

    pub fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Keeps it moving, as while a game loads.
    pub fn stir(&mut self) {
        self.energy = self.energy.max(0.8);
    }

    /// Goes on by some seconds. `false` if it stands still now.
    pub fn step(&mut self, passed: f32, animated: bool) -> bool {
        if !animated {
            (self.color, self.energy, self.wave[2]) = (self.wanted, 0.0, 10.0);
            return false;
        }
        let passed = passed.min(0.05);
        self.time += passed * self.energy * 3.0;
        self.energy *= (-passed * 1.9).exp();
        self.wave[2] += passed;
        let near = 1.0 - (-passed * 6.0).exp();
        for (color, wanted) in self.color.iter_mut().zip(self.wanted) {
            *color += (wanted - *color) * near;
        }
        if self.energy < 0.02 {
            self.changed |= self.energy != 0.0;
            (self.energy, self.color) = (0.0, self.wanted);
            return false;
        }
        true
    }

    fn bytes(&self, [width, height]: [u32; 2]) -> Vec<u8> {
        let [r, g, b] = self.color;
        let mut floats = vec![width as f32, height as f32, self.time, self.reveal, r, g, b, 1.0];
        floats.extend(self.wave);
        floats.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
}

impl Scene {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Scene {
        let shader = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview: None,
            cache: None,
        });
        Scene { pipeline, state: State::new() }
    }

    pub fn state(&mut self) -> &mut State {
        &mut self.state
    }

    pub fn draw(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, size: [u32; 2]) {
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("scene"),
            contents: &self.state.bytes(size),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_can_be_drawn() {
        let Some((device, _)) = pollster::block_on(renegaderender::open()) else { return };
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        Scene::new(&device, wgpu::TextureFormat::Rgba8Unorm);
        let error = pollster::block_on(device.pop_error_scope());
        assert!(error.is_none(), "{error:?}");
    }

    #[test]
    fn it_comes_to_rest() {
        let mut state = State::new();
        state.light([0.0, 0.0, 1.0]);
        let steps = (0..2000).take_while(|_| state.step(0.016, true)).count();
        assert!((60..400).contains(&steps), "{steps}");
        assert_eq!(state.color, [0.0, 0.0, 1.0]);
    }
}
