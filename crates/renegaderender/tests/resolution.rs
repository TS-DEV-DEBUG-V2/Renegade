// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/resolution.rs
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

//! The internal resolution can change at any time, without the program noticing. In a file of its own, as it counts for all
//! renderers of a process.

use std::sync::Arc;

use renegademaxwell::render::*;
use renegademaxwell::shader::{Binding, Program};
use renegaderender::{set_resolution, GpuRenderer};

const SIZE: [u32; 2] = [640, 360];
const DEPTH: u64 = 0x10_0000;
const FIRST: Target = Target { at: 0x100_0000, width: SIZE[0], height: SIZE[1], format: Format::Rgba8 };
const SECOND: Target = Target { at: 0x200_0000, ..FIRST };

/// The start is the same as in programs that were translated.
fn program(result: &str, format: Option<Format>) -> Arc<Program> {
    let texture = match format {
        Some(Format::Depth) => "@group(0) @binding(1) var t: texture_depth_2d;",
        Some(_) => "@group(0) @binding(1) var t: texture_2d<f32>;",
        None => "",
    };
    let wgsl = format!(
        "struct Setup {{ scale: vec4f, offset: vec4f, ids: vec4u, z: vec4u }}
@group(0) @binding(0) var<uniform> u: Setup;
{texture}
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.5, 1.0);
}}
@fragment fn fragment(@builtin(position) at: vec4f) -> @location(0) vec4f {{ return {result}; }}"
    );
    let bindings = format.map(|_| Binding::Texture { shape: Shape::Flat, sampler: None }).into_iter().collect();
    Arc::new(Program { wgsl, bindings, attributes: Vec::new(), colors: 1, origin: None })
}

fn draw(program: &Arc<Program>, target: Target, from: Option<(u64, Format)>, depth: bool, area: Area) -> Draw {
    let sampler = Sampler {
        wrap: [Wrap::Clamp; 3],
        border: Border::Black,
        linear_magnify: false,
        linear_minify: false,
        linear_levels: None,
        levels: [0; 2],
        compare: Compare::Always,
        anisotropy: 1,
    };
    let key = |(at, format)| TextureKey { at, width: SIZE[0], height: SIZE[1], format, levels: 1, layers: 1, is_volume: false };
    Draw {
        program: program.clone(),
        state: State {
            topology: Topology::Triangles,
            colors: vec![ColorState { blend: None, mask: 15 }],
            cull: None,
            front_is_clockwise: false,
            bias: None,
        },
        targets: vec![Some(target)],
        size: SIZE,
        depth: depth.then_some(Depth { at: DEPTH, compare: Compare::Always, write: true, stencil: None }),
        area,
        blend_constant: [0.0; 4],
        setup: vec![0; 64],
        constants: Vec::new(),
        textures: from.map(|from| (key(from), sampler)).into_iter().collect(),
        storage: Vec::new(),
        images: Vec::new(),
        instanced: 0,
        rows: Vec::new(),
        instances: 1,
        counted: None,
        vertices: Default::default(),
        indices: numbers(&[0, 1, 2]),
        group: 0,
    }
}

/// The picture of a target, with the red of one of its pixels by its place from 0 to 1.
fn picture(gpu: &mut GpuRenderer, at: u64) -> ((u32, u32), impl Fn(f32, f32) -> u8) {
    let mut pixels = Vec::new();
    let size = gpu.picture(at, &mut pixels).unwrap();
    (size, move |x, y| {
        let (x, y) = ((x * size.0 as f32) as usize, (y * size.1 as f32) as usize);
        pixels[(y * size.0 as usize + x) * 4]
    })
}

#[test]
fn resolution_changes_at_any_time() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue);
    let all = [0, 0, SIZE[0], SIZE[1]];
    // The right half, and with that the depth, too.
    let white = program("vec4f(1.0)", None);
    let half = draw(&white, FIRST, None, true, [320, 0, 320, 360]);
    let clear = Clear {
        target: Some(FIRST),
        color: [0.0; 4],
        mask: 15,
        depth: Some((DEPTH, SIZE, 1.0)),
        stencil: None,
        area: all,
    };
    gpu.clear(clear);
    gpu.draw(half);
    assert_eq!(picture(&mut gpu, FIRST.at).0, (640, 360));

    for (percent, size) in [(200, (1280, 720)), (50, (320, 180)), (150, (960, 540)), (100, (640, 360))] {
        set_resolution(percent);
        // What was there stays, although only a corner is drawn on.
        gpu.draw(draw(&white, FIRST, None, true, [0, 0, 64, 36]));
        let (now, red) = picture(&mut gpu, FIRST.at);
        assert_eq!(now, size, "at {percent} %");
        let seen = [red(0.05, 0.05), red(0.3, 0.5), red(0.7, 0.5), red(0.95, 0.95)];
        assert_eq!(seen, [255, 0, 255, 255], "at {percent} %");

        // The program hears how much larger its target and its texture are.
        let told = "vec4f(u.scale.w / 8.0, f32(u.z.x >> 4u & 0xfffu) / 2048.0, 0.0, 1.0)";
        let told = program(&format!("{told} + 0.0 * textureLoad(t, vec2i(), 0)"), Some(Format::Rgba8));
        gpu.draw(draw(&told, SECOND, Some((FIRST.at, Format::Rgba8)), false, all));
        let mut pixels = Vec::new();
        assert_eq!(gpu.picture(SECOND.at, &mut pixels), Some(size));
        let expected = percent as f32 / 100.0 / 8.0 * 255.0;
        assert!((pixels[0] as f32 - expected).abs() <= 1.0, "{} at {percent} %", pixels[0]);
        let expected = if percent == 100 { 0.0 } else { expected };
        assert!((pixels[1] as f32 - expected).abs() <= 1.0, "{} at {percent} %", pixels[1]);

        // Depth keeps its contents as well.
        let look = program("vec4f(textureLoad(t, vec2i(at.xy), 0))", Some(Format::Depth));
        gpu.draw(draw(&look, SECOND, Some((DEPTH, Format::Depth)), false, all));
        let red = picture(&mut gpu, SECOND.at).1;
        assert_eq!([red(0.3, 0.5), red(0.7, 0.5)].map(|v| v > 200), [true, false], "depth at {percent} %");

        // Memory gets as many pixels as the program knows of.
        let contents = gpu.contents(FIRST.at).unwrap();
        assert_eq!((contents.width, contents.height), (640, 360), "at {percent} %");
        let pixel = |x: usize, y: usize| contents.data[(y * 640 + x) * contents.unit];
        assert_eq!([pixel(10, 10), pixel(200, 180), pixel(600, 180)], [255, 0, 255], "at {percent} %");
    }
}
