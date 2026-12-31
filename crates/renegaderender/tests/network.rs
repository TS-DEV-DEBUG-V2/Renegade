// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/network.rs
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

//! Compares the network with what another program makes of the same weights. `RENEGADE_RIFE` is a folder with two pictures
//! of 320x192 as raw RGBA, `a.raw` and `b.raw`, and the one between, `out.raw`. Without it there is nothing to compare.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use renegaderender::{wgpu, Frames, Method};

const SIZE: wgpu::Extent3d = wgpu::Extent3d { width: 320, height: 192, depth_or_array_layers: 1 };
const LAYOUT: wgpu::TexelCopyBufferLayout =
    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE.width * 4), rows_per_image: None };

#[test]
fn the_network_makes_what_it_should() {
    let Some(folder) = std::env::var_os("RENEGADE_RIFE").map(PathBuf::from) else { return };
    let (device, queue) = pollster::block_on(renegaderender::open()).expect("a GPU");
    let read = |name: &str| std::fs::read(folder.join(name)).unwrap();
    let texture = |pixels: &[u8]| {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: SIZE,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(texture.as_image_copy(), pixels, LAYOUT, SIZE);
        texture
    };
    let (start, mut frames) = (Instant::now(), Frames::new(&device));
    frames.set(Method::Rife, 2);
    let mut encoder = device.create_command_encoder(&Default::default());
    let second = start + Duration::from_millis(100);
    for (name, at) in [("a.raw", start), ("b.raw", second)] {
        frames.take(&device, &mut encoder, &texture(&read(name)), [0, 0, SIZE.width, SIZE.height], [false; 2], at);
    }
    let (made, _) = frames.show(&device, &mut encoder, second + Duration::from_millis(25)).expect("there are two");
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (SIZE.width * SIZE.height * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(made.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: LAYOUT }, SIZE);
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::Maintain::Wait);
    let made = buffer.slice(..).get_mapped_range().to_vec();
    std::fs::write(folder.join("made.raw"), &made).unwrap();
    let off: Vec<u32> = made.iter().zip(&read("out.raw")).map(|(a, b)| a.abs_diff(*b) as u32).collect();
    let mean = off.iter().sum::<u32>() as f32 / off.len() as f32;
    println!("{mean:.3} off on average, {} at most", off.iter().max().unwrap());
    assert!(mean < 0.5, "{mean}");
}
