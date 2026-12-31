// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/recorded.rs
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

//! Measures generated pictures against real ones that were recorded from a game. `RENEGADE_RECORDED` is a folder with
//! pictures of 1280x720 as raw RGBA, called `0000.raw` and so on. Without it there is nothing to measure.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use renegaderender::{wgpu, Frames, Method};

const SIZE: wgpu::Extent3d = wgpu::Extent3d { width: 1280, height: 720, depth_or_array_layers: 1 };
const LAYOUT: wgpu::TexelCopyBufferLayout =
    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE.width * 4), rows_per_image: None };

struct Host {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Host {
    fn texture(&self, pixels: &[u8]) -> wgpu::Texture {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: SIZE,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(texture.as_image_copy(), pixels, LAYOUT, SIZE);
        texture
    }

    fn pixels(&self, texture: &wgpu::Texture) -> Vec<u8> {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (SIZE.width * SIZE.height * 4) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: LAYOUT }, SIZE);
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::Maintain::Wait);
        let pixels = buffer.slice(..).get_mapped_range().to_vec();
        pixels
    }

    fn middle(&self, frames: &mut Frames, earlier: Option<&wgpu::Texture>, before: &wgpu::Texture, after: &wgpu::Texture) -> Vec<u8> {
        self.pixels(&self.both(frames, earlier, before, after))
    }

    /// The picture between two. Some methods also look at the one before them.
    fn both(&self, frames: &mut Frames, earlier: Option<&wgpu::Texture>, before: &wgpu::Texture, after: &wgpu::Texture) -> wgpu::Texture {
        let start = Instant::now();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let whole = [0, 0, SIZE.width, SIZE.height];
        frames.forget();
        let between = Duration::from_millis(100);
        if let Some(earlier) = earlier {
            frames.take(&self.device, &mut encoder, earlier, whole, [false; 2], start - between);
        }
        frames.take(&self.device, &mut encoder, before, whole, [false; 2], start);
        let second = start + between;
        frames.take(&self.device, &mut encoder, after, whole, [false; 2], second);
        let (made, _) = frames.show(&self.device, &mut encoder, second + Duration::from_millis(25)).expect("there are two");
        self.queue.submit([encoder.finish()]);
        made
    }
}

/// How far colors are off on average, and how many pixels in a hundred are clearly wrong.
fn wrong(a: &[u8], b: &[u8]) -> (f32, f32) {
    let (mut sum, mut far) = (0u64, 0u32);
    for (a, b) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let off = (0..3).map(|i| a[i].abs_diff(b[i]) as u32).sum::<u32>();
        sum += off as u64;
        far += (off > 90) as u32;
    }
    let all = (a.len() / 4) as f32;
    (sum as f32 / 3.0 / all, far as f32 / all * 100.0)
}

#[test]
fn generated_pictures_are_like_real_ones() {
    let Some(folder) = std::env::var_os("RENEGADE_RECORDED").map(PathBuf::from) else { return };
    let (device, queue) = pollster::block_on(renegaderender::open()).expect("a GPU");
    let host = Host { device, queue };
    let read = |i: usize| std::fs::read(folder.join(format!("{i:04}.raw")));
    let pictures: Vec<_> = (0..).map_while(|i| read(i).ok()).collect();
    let save = std::env::var_os("RENEGADE_SAVE").is_some_and(|v| !v.is_empty());
    // The user's own DLL, if there is one.
    let dll = std::env::var_os("RENEGADE_LOSSLESS").map(|file| std::fs::read(file).expect("the DLL"));
    for method in [Method::Mix, Method::Motion, Method::Fine, Method::Rife, Method::Lossless] {
        // Only one of them, to try something out.
        if std::env::var("RENEGADE_METHOD").is_ok_and(|only| !format!("{method:?}").eq_ignore_ascii_case(&only)) {
            continue;
        }
        let mut frames = Frames::new(&host.device);
        if method == Method::Lossless {
            let Some(dll) = &dll else { continue };
            let start = Instant::now();
            let shaders = renegaderender::lossless::Shaders::read(dll).expect("shaders");
            frames.set_lossless(renegaderender::lossless::Lossless::new(&host.device, &shaders).expect("working shaders"));
            println!("{method:?}: ready after {:.1} s", start.elapsed().as_secs_f32());
        }
        frames.set(method, 2);
        // How long the GPU needs for one new picture and one between.
        if let [a, b, ..] = &pictures[..] {
            const TIMES: u32 = 100;
            let (a, b) = (host.texture(a), host.texture(b));
            host.middle(&mut frames, None, &a, &b);
            let start = Instant::now();
            for _ in 0..TIMES {
                host.both(&mut frames, None, &a, &b);
            }
            host.device.poll(wgpu::Maintain::Wait);
            println!("{method:?}: {:.2} ms for each", start.elapsed().as_secs_f32() * 1000.0 / TIMES as f32);
        }
        let mut all = Vec::new();
        for (i, three) in pictures.windows(3).enumerate() {
            let earlier = i.checked_sub(2).map(|i| host.texture(&pictures[i]));
            let made = host.middle(&mut frames, earlier.as_ref(), &host.texture(&three[0]), &host.texture(&three[2]));
            all.push(wrong(&made, &three[1]));
            if save {
                std::fs::write(folder.join(format!("{method:?}-{:04}.made", i + 1)), &made).unwrap();
            }
        }
        let count = all.len().max(1) as f32;
        let (off, far) = all.iter().fold((0.0, 0.0), |s, v| (s.0 + v.0, s.1 + v.1));
        println!("{method:?}: {:.3} off, {:.3} % wrong", off / count, far / count);
        let each: Vec<String> = all.iter().map(|v| format!("{:.1}", v.1)).collect();
        println!("  {}", each.join(" "));
    }
}
