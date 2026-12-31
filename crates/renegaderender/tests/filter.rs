// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/filter.rs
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

use renegaderender::{wgpu, Filter, Presenter};

/// Shows a picture and brings back what is on the screen.
fn show(filter: Filter, side: u32, picture: &[u8], shown: u32) -> Option<Vec<u8>> {
    show_sharpened(filter, 0, side, picture, shown)
}

fn show_sharpened(filter: Filter, sharpness: u32, side: u32, picture: &[u8], shown: u32) -> Option<Vec<u8>> {
    let (device, queue) = pollster::block_on(renegaderender::open())?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let size = wgpu::Extent3d { width: shown, height: shown, depth_or_array_layers: 1 };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut presenter = Presenter::new(&device, format);
    presenter.set_filter(filter);
    presenter.set_sharpness(sharpness);
    presenter.set_picture(&device, &queue, side, side, picture);
    let mut encoder = device.create_command_encoder(&Default::default());
    presenter.draw(&mut encoder, &target.create_view(&Default::default()), (shown, shown));
    let row = (shown * 4).next_multiple_of(256);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (shown * row) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
    encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, size);
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::Maintain::Wait);
    let data = buffer.slice(..).get_mapped_range();
    Some(data.chunks(row as usize).flat_map(|line| &line[..shown as usize * 4]).copied().collect())
}

/// A circle and slanted lines, with smooth edges in any size.
fn drawing(side: u32) -> Vec<u8> {
    const PARTS: u32 = 4;
    let is_bright = |x: f32, y: f32| {
        let from_middle = (x - 0.5).hypot(y - 0.5);
        if from_middle < 0.35 { from_middle > 0.25 } else { ((x * 2.0 + y) * 6.0).fract() < 0.4 }
    };
    let mut pixels = Vec::new();
    for at in 0..side * side {
        let part = |i: u32| (i as f32 + 0.5) / PARTS as f32;
        let place = |i: u32, j: u32| (((at % side) as f32 + part(i)) / side as f32, ((at / side) as f32 + part(j)) / side as f32);
        let bright = (0..PARTS * PARTS).map(|n| place(n % PARTS, n / PARTS)).filter(|p| is_bright(p.0, p.1)).count() as u32;
        let value = (30 + bright * 200 / (PARTS * PARTS)) as u8;
        pixels.extend([value, value, value, 255]);
    }
    pixels
}

fn off(a: &[u8], b: &[u8]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / a.len() as f32
}

#[test]
fn sharp_is_closer_to_the_real_thing() {
    for (small, large) in [(96, 144), (96, 192), (96, 288)] {
        let real = drawing(large);
        let picture = drawing(small);
        let Some(smooth) = show(Filter::Smooth, small, &picture, large) else { return };
        let sharp = show(Filter::Sharp, small, &picture, large).unwrap();
        let (smooth, sharp) = (off(&smooth, &real), off(&sharp, &real));
        let fsr = [0, 60].map(|s| off(&show_sharpened(Filter::Fsr, s, small, &picture, large).unwrap(), &real));
        println!("{small} to {large}: {smooth:.2} off smooth, {sharp:.2} sharp, {fsr:.2?} FSR");
        assert!(fsr[0] < smooth * 0.9 && fsr[1] < smooth * 0.9);
        assert!(sharp < smooth * 0.85);
    }
}

#[test]
fn nothing_is_left_out_when_it_gets_smaller() {
    let picture = drawing(256);
    let Some(sharp) = show(Filter::Sharp, 256, &picture, 64) else { return };
    assert!(off(&sharp, &drawing(64)) < 6.0);
}

#[test]
fn pixels_stay_squares() {
    let picture = [[0, 0, 0, 255], [255; 4], [255; 4], [0, 0, 0, 255]].concat();
    let Some(shown) = show(Filter::Pixels, 2, &picture, 8) else { return };
    for (i, pixel) in shown.chunks(4).enumerate() {
        let is_bright = (i % 8 < 4) != (i / 8 < 4);
        assert_eq!(pixel[0], if is_bright { 255 } else { 0 }, "at {}, {}", i % 8, i / 8);
    }
}

/// What does not change in size must not change at all.
#[test]
fn every_way_keeps_a_picture_of_the_same_size() {
    let picture = drawing(64);
    for filter in Filter::ALL {
        let Some(shown) = show(filter, 64, &picture, 64) else { return };
        assert!(off(&shown, &picture) < 0.01, "{filter:?}");
    }
}
