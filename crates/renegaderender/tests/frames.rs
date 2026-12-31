// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/frames.rs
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

//! Pictures between two others show things where they are at that moment.

use std::time::{Duration, Instant};

use renegaderender::{wgpu, Frames, Method};

const SIZE: [u32; 2] = [960, 540];

/// Something without a pattern that repeats, from 0 to 1.
fn noise(x: i32, y: i32) -> f32 {
    let at = |x: i32, y: i32| ((x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)).wrapping_mul(1_274_126_177) >> 16 & 0xff) as f32;
    let (left, top) = (x.div_euclid(16), y.div_euclid(16));
    let (right, down) = (x.rem_euclid(16) as f32 / 16.0, y.rem_euclid(16) as f32 / 16.0);
    let line = |y| at(left, y) * (1.0 - right) + at(left + 1, y) * right;
    (line(top) * (1.0 - down) + line(top + 1) * down) / 255.0
}

/// A wall that moves to the left, with a bright box before it that moves down, and a sign that rests.
fn scene(time: f32) -> Vec<u8> {
    let (wall, fall) = ((time * 48.0) as i32, (time * 40.0) as i32);
    let mut pixels = Vec::new();
    for y in 0..SIZE[1] as i32 {
        for x in 0..SIZE[0] as i32 {
            let value = if (40..200).contains(&x) && (30..60).contains(&y) {
                if (x / 6 + y / 6) % 2 == 0 { 255.0 } else { 0.0 }
            } else if (400..560).contains(&x) && (180..320).contains(&(y - fall)) {
                170.0 + noise(x, y - fall) * 80.0
            } else {
                noise(x + wall, y) * 140.0
            };
            pixels.extend([value as u8, value as u8, value as u8, 255]);
        }
    }
    pixels
}

struct Host {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Host {
    fn texture(&self, pixels: &[u8]) -> wgpu::Texture {
        let size = wgpu::Extent3d { width: SIZE[0], height: SIZE[1], depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE[0] * 4), rows_per_image: None };
        self.queue.write_texture(texture.as_image_copy(), pixels, layout, size);
        texture
    }

    fn pixels(&self, texture: &wgpu::Texture) -> Vec<u8> {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (SIZE[0] * SIZE[1] * 4) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE[0] * 4), rows_per_image: None };
        encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, texture.size());
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::Maintain::Wait);
        let pixels = buffer.slice(..).get_mapped_range().to_vec();
        pixels
    }

    /// The picture at some time between two others.
    fn between(&self, method: Method, [before, after]: [&[u8]; 2], times: u32, step: u32) -> Vec<u8> {
        let mut frames = Frames::new(&self.device);
        frames.set(method, times);
        let start = Instant::now();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let whole = [0, 0, SIZE[0], SIZE[1]];
        frames.take(&self.device, &mut encoder, &self.texture(before), whole, [false; 2], start);
        assert!(frames.show(&self.device, &mut encoder, start).is_none(), "one picture is not enough");
        let second = start + Duration::from_millis(100);
        frames.take(&self.device, &mut encoder, &self.texture(after), whole, [false; 2], second);
        let now = second + Duration::from_millis(100) * (step * 2 - 1) / (times * 2);
        let (texture, next) = frames.show(&self.device, &mut encoder, now).unwrap();
        assert_eq!(next.is_none(), step == times);
        self.queue.submit([encoder.finish()]);
        self.pixels(&texture)
    }
}

/// How far pixels are from what they should be on average, and how many are far off, in percent.
fn wrong(a: &[u8], b: &[u8]) -> (f32, f32) {
    let all = (a.len() / 4) as f32;
    let far = |i: usize| (a[i * 4] as f32 - b[i * 4] as f32).abs();
    let sum: f32 = (0..a.len() / 4).map(far).sum();
    (sum / all, (0..a.len() / 4).filter(|&i| far(i) > 40.0).count() as f32 / all * 100.0)
}

#[test]
fn things_are_on_their_way() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    let host = Host { device, queue };
    let (before, after) = (scene(0.0), scene(1.0));
    let both = [&before[..], &after[..]];
    let half = scene(0.5);
    let mixed = wrong(&host.between(Method::Mix, both, 2, 1), &half);
    for method in [Method::Motion, Method::Fine] {
        let made = host.between(method, both, 2, 1);
        let found = wrong(&made, &half);
        eprintln!("{method:?}: {found:?}, and mixed: {mixed:?}");
        // The surroundings of the box, which was or will be before them, cannot be known: about 2 % of the picture.
        assert!(found.0 < 2.5 && found.1 < 2.2 && found.0 * 4.0 < mixed.0, "{method:?}: {found:?}, and mixed: {mixed:?}");
        let quarter = wrong(&host.between(method, both, 4, 1), &scene(0.25));
        assert!(quarter.0 < 4.0, "{method:?} after a quarter: {quarter:?}");
        assert!(wrong(&host.between(method, both, 2, 2), &after).0 < 0.5, "the new picture comes last, as it is");
    }
    // Nothing is made up between two scenes that have nothing to do with each other.
    let other: Vec<u8> = scene(20.0).iter().enumerate().map(|(i, v)| if i % 4 == 3 { 255 } else { 255 - v }).collect();
    let cut = wrong(&host.between(Method::Motion, [&before, &other], 2, 1), &before);
    assert!(cut.0 < 0.5, "a cut: {cut:?}");
    // A window opens over a picture that rests. It is there or not, but nothing is torn into pieces.
    let mut window = before.clone();
    for y in 120..460 {
        for x in 200..460 {
            let i = (y * SIZE[0] as usize + x) * 4;
            window[i..i + 3].fill(if (x / 9 + y / 14) % 5 == 0 { 20 } else { 250 });
        }
    }
    for method in [Method::Motion, Method::Fine] {
        let made = host.between(method, [&before, &window], 2, 1);
        if let Ok(folder) = std::env::var("SAVE_FRAMES") {
            std::fs::write(format!("{folder}/{method:?}.raw"), &made).unwrap();
        }
        let torn = (0..made.len() / 4).filter(|i| {
            let far = |other: &[u8]| made[i * 4].abs_diff(other[i * 4]) > 40;
            far(&before) && far(&window)
        });
        let torn = torn.count() as f32 / (made.len() / 4) as f32 * 100.0;
        eprintln!("{method:?}: {torn} % of a window that opens is torn");
        assert!(torn < 0.5, "{method:?}: {torn} %");
    }
}
