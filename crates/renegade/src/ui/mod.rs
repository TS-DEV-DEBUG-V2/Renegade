// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/mod.rs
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

//! Everything that is drawn over or instead of a program: the launcher, the menu, and messages.

pub mod accounts;
mod console;
pub mod controls;
mod debug;
mod choose;
mod deep;
pub mod dialog;
pub mod keyboard;
pub mod github;
pub mod face;
mod figures;
mod graphics;
mod hands;
mod icons;
pub mod logo;
pub mod looks;
mod mark;
pub mod menu;
pub mod notices;
#[cfg(test)]
mod picture;
mod progress;
mod rows;
mod seats;
pub mod scene;
pub mod shaders;
pub mod shell;
mod statue;
pub mod steer;
pub mod theme;
mod trouble;
#[cfg(test)]
mod pictures;
mod tryout;

use std::time::{Duration, Instant};

use egui_wgpu::ScreenDescriptor;
use renegaderender::wgpu;
use winit::event::WindowEvent;
use winit::window::Window;

/// egui in this window. It only runs when something changed or moves.
pub struct Gui {
    pub context: egui::Context,
    input: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    /// When it wants to be drawn again even if nothing happens.
    pub next: Option<Instant>,
}

impl Gui {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, window: &Window) -> Gui {
        let context = theme::context();
        let largest = device.limits().max_texture_dimension_2d as usize;
        let scale = window.scale_factor() as f32;
        let input =
            egui_winit::State::new(context.clone(), egui::ViewportId::ROOT, window, Some(scale), None, Some(largest));
        Gui { context, input, renderer: egui_wgpu::Renderer::new(device, format, None, 1, true), next: None }
    }

    /// Whether the event changes how things look.
    pub fn event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.input.on_window_event(window, event).repaint
    }

    /// Gives arrows and gamepads a place to start from.
    pub fn focus(&mut self) {
        if self.context.memory(|m| m.focused().is_none()) {
            self.press(egui::Key::Tab);
        }
    }

    /// A key that comes from elsewhere, as from a gamepad.
    pub fn press(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.input.egui_input_mut().events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        window: &Window,
        size: [u32; 2],
        show: impl FnMut(&egui::Context),
    ) {
        const NEVER: Duration = Duration::from_secs(3600);
        let input = self.input.take_egui_input(window);
        let output = self.context.run(input, show);
        self.input.handle_platform_output(window, output.platform_output.clone());
        let wait = output.viewport_output.get(&egui::ViewportId::ROOT).map_or(NEVER, |v| v.repaint_delay);
        self.next = (wait < NEVER).then(|| Instant::now() + wait);
        paint(&self.context, &mut self.renderer, device, queue, encoder, view, size, output);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn paint(
    context: &egui::Context,
    renderer: &mut egui_wgpu::Renderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    size: [u32; 2],
    output: egui::FullOutput,
) {
    let screen = ScreenDescriptor { size_in_pixels: size, pixels_per_point: output.pixels_per_point };
    let shapes = context.tessellate(output.shapes, output.pixels_per_point);
    for (id, change) in &output.textures_delta.set {
        renderer.update_texture(device, queue, *id, change);
    }
    // Only callbacks make command buffers of their own, and there are none.
    renderer.update_buffers(device, queue, encoder, &shapes, &screen);
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("ui"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    renderer.render(&mut pass.forget_lifetime(), &shapes, &screen);
    for id in &output.textures_delta.free {
        renderer.free_texture(id);
    }
}
