// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/depth.rs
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

//! Programs draw something, and then decide by its depth where it is. That has to work in every frame, not just the first.

use std::sync::Arc;

use renegademaxwell::render::*;
use renegademaxwell::shader::{Binding, Program};
use renegaderender::{AheadRenderer, GpuRenderer};

const SIDE: u32 = 512;
const DEPTH: u64 = 0x10_0000;
const SIZE: [u32; 2] = [SIDE; 2];

fn target(number: u64, format: Format) -> Target {
    Target { at: 0x100_0000 * (number + 1), width: SIDE, height: SIDE, format }
}

fn program(fragment: &str, bindings: Vec<Binding>, colors: usize) -> Arc<Program> {
    let wgsl = format!(
        "struct Setup {{ depth: vec4f }}
@group(0) @binding(0) var<uniform> u: Setup;
@group(0) @binding(1) var t: texture_depth_2d;
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, u.depth.x, 1.0);
}}
{fragment}"
    );
    Arc::new(Program { wgsl, bindings, attributes: Vec::new(), colors, origin: None })
}

fn draw(program: &Arc<Program>, targets: &[Target], depth: Option<(Compare, bool)>, area: Area, looks: bool) -> Draw {
    let key = TextureKey { at: DEPTH, width: SIDE, height: SIDE, format: Format::Depth, levels: 1, layers: 1, is_volume: false };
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
    Draw {
        program: program.clone(),
        state: State {
            topology: Topology::Triangles,
            colors: vec![ColorState { blend: None, mask: 15 }; targets.len()],
            cull: None,
            front_is_clockwise: false,
            bias: None,
        },
        targets: targets.iter().copied().map(Some).collect(),
        size: SIZE,
        depth: depth.map(|(compare, write)| Depth { at: DEPTH, compare, write, stencil: None }),
        area,
        blend_constant: [0.0; 4],
        setup: [0.99f32, 0.0, 0.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect(),
        constants: Vec::new(),
        textures: if looks { vec![(key, sampler)] } else { Vec::new() },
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

/// The steps of a program that lights things after drawing them.
#[test]
fn depth_is_seen_in_every_frame() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    check(&mut GpuRenderer::new(device.clone(), queue.clone()));
    check(&mut AheadRenderer::new(device, queue).unwrap());
}

fn check(gpu: &mut dyn Renderer) {
    let texture = || vec![Binding::Texture { shape: Shape::Flat, sampler: None }];
    let two = "struct Out { @location(0) a: vec4f, @location(1) b: vec4f }\n@fragment fn fragment(";
    let solid = program(&format!("{two}) -> Out {{ return Out(vec4f(1.0), vec4f(1.0)); }}"), Vec::new(), 2);
    let look = "@builtin(position) at: vec4f) ->";
    let value = "vec4f(1.0 - step(1.0, textureLoad(t, vec2i(at.xy), 0)))";
    let light = program(&format!("{two}{look} Out {{ return Out({value}, {value}); }}"), texture(), 2);
    let combine = program(&format!("@fragment fn fragment({look} @location(0) vec4f {{ return {value}; }}"), texture(), 1);
    let base = [target(0, Format::Rgba8), target(1, Format::Rgba8)];
    let lit = [target(2, Format::Rg11B10Float), target(3, Format::Rg11B10Float)];
    let last = target(4, Format::Rgba8);
    let all = [0, 0, SIDE, SIDE];
    // The memory had a picture in it before, which the program does not need any more.
    let old = Target { at: DEPTH, width: SIDE, height: SIDE, format: Format::Rgba16Float };
    let gone = target(5, Format::Rgba8);
    gpu.draw(draw(&solid, &[old, gone], None, [0, 0, 300, SIDE], false));
    assert_eq!(gpu.surface(DEPTH), Some(Kind::Float));
    let mut wrong = Vec::new();
    for frame in 0..12u32 {
        let clear = |target, mask, depth, stencil| Clear {
            target: Some(target),
            color: [0.0; 4],
            mask,
            depth: if depth { Some((DEPTH, SIZE, 1.0)) } else { None },
            stencil: if stencil { Some((DEPTH, SIZE, 0)) } else { None },
            area: all,
        };
        gpu.clear(clear(base[0], 15, false, false));
        gpu.clear(clear(base[1], 15, false, false));
        gpu.clear(clear(base[0], 0, true, true));
        gpu.draw(draw(&solid, &base, Some((Compare::LessEqual, true)), [frame * 40, 100, 40, 300], false));
        assert_eq!(gpu.surface(DEPTH), Some(Kind::Depth));
        gpu.clear(clear(lit[0], 15, false, false));
        gpu.clear(clear(lit[1], 15, false, false));
        gpu.draw(draw(&light, &lit, None, all, true));
        gpu.draw(draw(&light, &lit, Some((Compare::LessEqual, false)), all, true));
        gpu.clear(clear(last, 15, false, true));
        gpu.draw(draw(&combine, &[last], None, all, true));
        // Reading makes the host wait, which can hide what goes wrong.
        if frame % 4 != 3 {
            gpu.image(last.at).unwrap();
            continue;
        }
        let mut pixels = Vec::new();
        gpu.picture(last.at, &mut pixels).unwrap();
        let row = &pixels[(200 * SIDE as usize * 4)..][..SIDE as usize * 4];
        let seen: Vec<u32> = (0..SIDE).filter(|x| row[*x as usize * 4] > 127).collect();
        let expected: Vec<u32> = (frame * 40..frame * 40 + 40).collect();
        if seen != expected {
            wrong.push((frame, seen.first().copied(), seen.len()));
        }
    }
    assert!(wrong.is_empty(), "frames with something in the wrong place: {wrong:?}");
}
