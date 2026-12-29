// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/present.rs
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

use renegaderender::{backends, wgpu, Presenter};

/// Draws a 2x1 picture on a square and looks at the pixels.
#[test]
fn picture_is_centered_and_keeps_its_colors() {
    const SIDE: u32 = 64;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends: backends(), ..Default::default() });
    let Some(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
        eprintln!("skipped: this machine has no graphics adapter");
        return;
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None)).unwrap();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let size = wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 };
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
    presenter.set_picture(&device, &queue, 2, 1, &[250, 100, 10, 255, 20, 40, 200, 0]);
    let mut encoder = device.create_command_encoder(&Default::default());
    presenter.draw(&mut encoder, &target.create_view(&Default::default()), (SIDE, SIDE));
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (SIDE * SIDE * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE * 4), rows_per_image: None };
    encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, size);
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::Maintain::Wait);
    let data = buffer.slice(..).get_mapped_range();
    let pixel = |x: u32, y: u32| -> [u8; 4] {
        let at = ((y * SIDE + x) * 4) as usize;
        data[at..at + 4].try_into().unwrap()
    };
    assert_eq!(pixel(2, 32), [250, 100, 10, 255]);
    assert_eq!(pixel(61, 32), [20, 40, 200, 255]);
    assert_eq!(pixel(32, 4), [0, 0, 0, 255]);
    assert_eq!(pixel(32, 60), [0, 0, 0, 255]);
}

/// Windows can have any size, and rounding must never push the picture out of them.
#[test]
fn any_size_of_window_works() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else { return };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut presenter = Presenter::new(&device, format);
    presenter.set_picture(&device, &queue, 1280, 720, &vec![0; 1280 * 720 * 4]);
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let sizes = (1..1500).map(|i| (i, (i * 7919) % 1100 + 1)).chain([(1, 1), (1, 4000), (4000, 1), (1279, 719), (333, 187)]);
    for (width, height) in sizes {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        presenter.draw(&mut encoder, &texture.create_view(&Default::default()), (width, height));
        queue.submit([encoder.finish()]);
    }
    let error = pollster::block_on(device.pop_error_scope());
    assert!(error.is_none(), "{error:?}");
}
