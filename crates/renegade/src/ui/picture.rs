// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/picture.rs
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

//! Pictures of the UI without a window, to look at while working on it:
//! `cargo test -p renegade pictures -- --ignored`, which saves them in the folder `target`.

use egui::{pos2, vec2, Event, RawInput, Rect};
use renegadekernel::{KeyboardKind, Question};
use renegaderender::{wgpu, Gpu};

use crate::input::{Bindings, Pad};
use crate::library::Program;
use crate::settings::Saved;
use crate::ui::controls::Held;
use crate::ui::logo::Logo;
use crate::ui::shell::{Page, Shell};
use crate::ui::{keyboard::Keyboard, paint, theme};

const SIZE: [u32; 2] = [1280, 720];

/// Draws for half a second, so that everything has arrived where it goes.
fn draw(gpu: &Gpu, name: &str, show: impl FnMut(&egui::Context)) {
    draw_with(gpu, name, theme::context(), pos2(700.0, 500.0), show);
}

fn draw_with(gpu: &Gpu, name: &str, context: egui::Context, pointer: egui::Pos2, show: impl FnMut(&egui::Context)) {
    draw_down(gpu, name, context, pointer, 0.0, show);
}

/// The same after scrolling down.
fn draw_down(
    gpu: &Gpu,
    name: &str,
    context: egui::Context,
    pointer: egui::Pos2,
    scrolls: f32,
    mut show: impl FnMut(&egui::Context),
) {
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = egui_wgpu::Renderer::new(&gpu.device, format, None, 1, true);
    let extent = wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (SIZE[0] * SIZE[1] * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    for i in 0..16 {
        let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(SIZE[0] as f32, SIZE[1] as f32)));
        // The pointer is over something, but does not press it.
        let mut events = vec![Event::PointerMoved(pointer)];
        if i < 4 && scrolls != 0.0 {
            let (unit, modifiers) = (egui::MouseWheelUnit::Point, Default::default());
            events.push(Event::MouseWheel { unit, delta: vec2(0.0, -scrolls / 4.0), modifiers });
        }
        let input = RawInput { screen_rect, time: Some(i as f64 * 0.1), events, focused: true, ..Default::default() };
        let output = context.run(input, &mut show);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let view = texture.create_view(&Default::default());
        let clear = wgpu::Color { r: 0.25, g: 0.4, b: 0.55, a: 1.0 };
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        }));
        paint(&context, &mut renderer, &gpu.device, &gpu.queue, &mut encoder, &view, SIZE, output);
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE[0] * 4), rows_per_image: None };
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout },
            extent,
        );
        gpu.queue.submit([encoder.finish()]);
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    buffer.slice(..).map_async(wgpu::MapMode::Read, |result| result.unwrap());
    gpu.device.poll(wgpu::Maintain::Wait);
    let pixels = buffer.slice(..).get_mapped_range().to_vec();
    let file = format!("{}/../../target/{name}.png", env!("CARGO_MANIFEST_DIR"));
    std::fs::write(file, crate::png::encode(SIZE[0], SIZE[1], &pixels)).unwrap();
}

#[test]
#[ignore = "only makes pictures"]
fn pictures() {
    let gpu = pollster::block_on(Gpu::open()).expect("a GPU");
    let (bindings, pad) = (Bindings::default(), Pad { name: Some("Pad".into()), ..Pad::default() });
    let question = Question { title: "Name of the player".into(), text: "Tux".into(), most: 16, ..Question::default() };
    let mut keyboard = Keyboard::new(question.clone());
    draw(&gpu, "ui-keyboard", |c| keyboard.show(c, &bindings, &pad));
    let kind = KeyboardKind::Numbers([Some('.'), None]);
    let problem = Some("That code is not right".into());
    let mut keyboard = Keyboard::new(Question { kind, problem, text: "12".into(), ..question });
    draw(&gpu, "ui-numbers", |c| keyboard.show(c, &bindings, &pad));
    draw(&gpu, "ui-loading", |c| {
        egui::CentralPanel::default().show(c, |ui| super::progress::show(ui, ui.max_rect().center(), (128, 512), 1.0));
    });
    let last = Some((std::time::Instant::now(), 9.0));
    draw(&gpu, "ui-shaders", |c| super::shaders::show(c, renegaderender::Building { ready: 40, waiting: 17, last }));
    let context = theme::context();
    let (logo, mut saved) = (Logo::new(&context), Saved::default());
    let mut menu = super::menu::Menu::default();
    menu.is_new = true;
    let mut passes = 0;
    draw_with(&gpu, "ui-menu", context, pos2(1270.0, 700.0), |c| {
        passes += 1;
        if passes == 3 {
            super::rows::focus_first(c);
        }
        let held = Held { keys: &[], pad: &pad, motion: Default::default(), leaving: 0.0 };
        menu.show(c, &logo, "Pokémon Violet", true, &mut saved.settings, &held);
    });
    let program = |name: &str| Program {
        path: name.into(),
        name: name.into(),
        author: "Someone".into(),
        version: "1.0".into(),
        kind: "Homebrew",
        size: 9 << 20,
        cover: None,
        problem: None,
    };
    for (page, name, pointer) in [
        (Page::Library, "ui-library", pos2(150.0, 350.0)),
        (Page::Library, "ui-options", pos2(900.0, 350.0)),
        (Page::Controls, "ui-controls", pos2(420.0, 46.0)),
        (Page::Settings, "ui-settings", pos2(140.0, 260.0)),
        (Page::Settings, "ui-graphics", pos2(500.0, 360.0)),
        (Page::Settings, "ui-console", pos2(500.0, 360.0)),
    ] {
        let context = theme::context();
        let (logo, mut saved, mut shell) = (Logo::new(&context), Saved::default(), Shell::new(false));
        let names = ["Super Haxagon", "FlappyBirdNX", "SuperTuxKart", "Balatro", "Another game", "The last one"];
        let programs = names.map(program).to_vec();
        shell.set_programs(&context, programs, &saved);
        saved.settings.folders = vec!["games".into(), "homebrew".into()];
        saved.settings.accounts.add();
        shell.go_to(page);
        if name == "ui-options" {
            shell.open_options();
        }
        saved.settings.filter = renegaderender::Filter::Fsr;
        let scrolls = [("ui-graphics", 640.0), ("ui-console", 1900.0)].iter().find(|s| s.0 == name).map_or(0.0, |s| s.1);
        draw_down(&gpu, name, context, pointer, scrolls, |c| {
            shell.show(c, &logo, &mut saved, &Held { keys: &[], pad: &pad, motion: Default::default(), leaving: 0.0 });
        });
    }
}
