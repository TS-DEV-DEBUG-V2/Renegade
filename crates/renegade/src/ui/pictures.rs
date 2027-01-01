// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/pictures.rs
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


//! Draws screens into files, to look at them without a window and a game: `cargo test -p renegade pictures -- --ignored`.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::{pos2, vec2, Context, Rect};
use egui_wgpu::wgpu;
use renegadekernel::{Choosing, Screen, Trouble, User, Wanted};

use super::dialog::Dialog;
use super::notices::{Notice, Notices};
use super::theme;
use crate::input::Pad;

const SIZE: [u32; 2] = [1280, 720];

/// Shows the same thing a few times, so that it has moved to its place, and keeps the last picture.
fn draw(gpu: &renegaderender::Gpu, name: &str, mut show: impl FnMut(&Context)) {
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
    const TIMES: usize = 4;
    let renegaderender::Gpu { device, queue, .. } = gpu;
    let context = theme::context();
    let mut renderer = egui_wgpu::Renderer::new(device, FORMAT, None, 1, false);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let size = egui_wgpu::ScreenDescriptor { size_in_pixels: SIZE, pixels_per_point: 1.0 };
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (SIZE[0] * SIZE[1] * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    for i in 0..TIMES {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(SIZE[0] as f32, SIZE[1] as f32));
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(i as f64 * 0.3), ..Default::default() };
        let output = context.run(input, |context| show(context));
        for (id, delta) in &output.textures_delta.set {
            renderer.update_texture(device, queue, *id, delta);
        }
        let shapes = context.tessellate(output.shapes, 1.0);
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.update_buffers(device, queue, &mut encoder, &shapes, &size);
        let gray = wgpu::Color { r: 0.25, g: 0.4, b: 0.5, a: 1.0 };
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(gray), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        renderer.render(&mut pass.forget_lifetime(), &shapes, &size);
        if i + 1 == TIMES {
            let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE[0] * 4), rows_per_image: None };
            let to = wgpu::TexelCopyBufferInfo { buffer: &buffer, layout };
            encoder.copy_texture_to_buffer(target.as_image_copy(), to, target.size());
        }
        queue.submit([encoder.finish()]);
        std::thread::sleep(Duration::from_millis(150));
    }
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::Maintain::Wait);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/pictures");
    std::fs::create_dir_all(&folder).unwrap();
    let pixels = buffer.slice(..).get_mapped_range();
    std::fs::write(folder.join(format!("{name}.png")), crate::png::encode(SIZE[0], SIZE[1], &pixels)).unwrap();
}

#[test]
#[ignore = "only for looking at what it draws"]
fn pictures_of_all_screens() {
    let gpu = pollster::block_on(renegaderender::Gpu::open()).expect("a GPU");
    let picture: Arc<[u8]> = crate::accounts::Accounts::default().all()[0].jpeg().into();
    let user = |i: u8, name: &str| User { id: [i; 16], name: name.into(), picture: picture.clone() };
    let users = vec![user(1, "Renegade"), user(2, "Juliana"), user(3, "Florian")];
    let trouble = |text: &str, details: &str| Trouble { code: "2168-0002".into(), text: text.into(), details: details.into() };
    let screens = [
        ("players", Screen::Players(Choosing { users, taken: vec![[3; 16]], can_skip: true })),
        ("trouble", Screen::Trouble(trouble("The saved data could not be read.\nPlease start the game again.", "More about it"))),
        ("trouble-short", Screen::Trouble(trouble("", ""))),
        (
            "controllers",
            Screen::Controllers(Wanted { least: 1, most: 2, takes_handheld: true, texts: vec!["Mario".into(), "Cappy".into()], is_other: false }),
        ),
    ];
    for (name, screen) in screens {
        let mut dialog = Dialog::new(screen).unwrap();
        draw(&gpu, name, |context| dialog.show(context, &[Pad { name: Some("Xbox 360 Controller for Windows".into()), ..Pad::default() }], &mut 1));
    }
    let mut notices = Notices::default();
    let face = image::load_from_memory(&picture).unwrap().thumbnail(128, 128).to_rgba8();
    let face = egui::ColorImage::from_rgba_unmultiplied([face.width() as usize, face.height() as usize], &face);
    notices.tell(Notice { title: "Renegade".into(), text: "plays Super Mario Odyssey".into(), picture: Some(face), is_round: true });
    draw(&gpu, "notice", |context| notices.show(context));
}

#[test]
#[ignore = "only for looking at what it draws"]
fn picture_of_the_mii_creator() {
    use crate::figures::Figure;
    let gpu = pollster::block_on(renegaderender::Gpu::open()).expect("a GPU");
    let (mut creator, mut pictures) = (super::figures::Creator::default(), super::accounts::Pictures::default());
    let mut settings = crate::settings::Settings::default();
    let looks: [(&str, &[(usize, u8)]); 4] = [
        ("Nova", &[(0, 8), (1, 1), (7, 0), (10, 16), (11, 2), (13, 5), (14, 13), (30, 2), (31, 21), (9, 1)]),
        ("Theo", &[(0, 3), (7, 2), (10, 34), (11, 0), (13, 4), (37, 3), (36, 0), (30, 23)]),
        ("Rosa", &[(0, 1), (1, 1), (7, 4), (10, 15), (11, 1), (13, 5), (30, 1), (40, 1), (41, 15)]),
        ("Kai", &[(0, 6), (7, 1), (10, 38), (11, 6), (13, 2), (14, 12), (30, 6)]),
    ];
    for (name, parts) in looks {
        let mut figure = Figure { name: name.into(), ..Figure::new() };
        parts.iter().for_each(|&(at, value)| figure.look[at] = value);
        settings.figures.push(figure);
    }
    draw(&gpu, "miis", |context| {
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(theme::PANEL).inner_margin(24.0)).show(context, |ui| {
            creator.show(ui, &mut pictures, &mut settings);
        });
    });
}
