// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/two_d/drawn.rs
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

//! Copies of pictures that were drawn. Memory does not have them, so each copy is a draw as well.

use std::sync::{Arc, OnceLock};

use super::*;
use crate::render::{Border, ColorState, Compare, Contents, Depth, Draw, Format, Kind, Renderer, Sampler, Shape, State, Target, TextureKey, Topology, Wrap};
use crate::shader::{Binding, Program};
use crate::three_d::target;

/// The place in the source is where to start, plus a step for each pixel from the corner of the place in the target.
const PLACES: &str = "
struct Copy { start: vec2f, step: vec2f, corner: vec2f }
@group(0) @binding(0) var<uniform> u: Copy;
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
fn place(at: vec4f) -> vec2f { return u.start + u.step * (floor(at.xy) - u.corner); }
";

/// Takes the pixels as they are. Steps are not exact, so a place just below the next pixel is that one.
fn exact(kind: Kind) -> Arc<Program> {
    static PROGRAMS: OnceLock<[Arc<Program>; 3]> = OnceLock::new();
    let programs = PROGRAMS.get_or_init(|| {
        ["f32", "i32", "u32"].map(|number| {
            let wgsl = format!(
                "{PLACES}@group(0) @binding(1) var source: texture_2d<{number}>;
@fragment fn fragment(@builtin(position) at: vec4f) -> @location(0) vec4<{number}> {{
    let last = vec2i(textureDimensions(source)) - 1;
    return textureLoad(source, clamp(vec2i(floor(place(at) + 0.002)), vec2i(0), last), 0);
}}
"
            );
            let bindings = vec![Binding::Texture { shape: Shape::Flat, sampler: None }];
            Arc::new(Program { wgsl, bindings, attributes: Vec::new(), colors: 1, origin: None })
        })
    });
    programs[match kind {
        Kind::Sint => 1,
        Kind::Uint => 2,
        _ => 0,
    }]
    .clone()
}

/// Mixes pixels that are next to each other.
fn smooth() -> Arc<Program> {
    static PROGRAM: OnceLock<Arc<Program>> = OnceLock::new();
    let make = || {
        let wgsl = format!(
            "{PLACES}@group(0) @binding(1) var source: texture_2d<f32>;
@group(1) @binding(0) var mixes: sampler;
@fragment fn fragment(@builtin(position) at: vec4f) -> @location(0) vec4f {{
    return textureSampleLevel(source, mixes, place(at) / vec2f(textureDimensions(source)), 0.0);
}}
"
        );
        let bindings = vec![Binding::Texture { shape: Shape::Flat, sampler: Some(false) }];
        Arc::new(Program { wgsl, bindings, attributes: Vec::new(), colors: 1, origin: None })
    };
    PROGRAM.get_or_init(make).clone()
}

/// The same for depth, which goes to a depth buffer again.
fn depth() -> Arc<Program> {
    static PROGRAM: OnceLock<Arc<Program>> = OnceLock::new();
    let make = || {
        let wgsl = format!(
            "{PLACES}@group(0) @binding(1) var source: texture_depth_2d;
@fragment fn fragment(@builtin(position) at: vec4f) -> @builtin(frag_depth) f32 {{
    let last = vec2i(textureDimensions(source)) - 1;
    return textureLoad(source, clamp(vec2i(floor(place(at) + 0.002)), vec2i(0), last), 0);
}}
"
        );
        let bindings = vec![Binding::Texture { shape: Shape::Flat, sampler: None }];
        Arc::new(Program { wgsl, bindings, attributes: Vec::new(), colors: 0, origin: None })
    };
    PROGRAM.get_or_init(make).clone()
}

/// A surface of this engine, as the 3D engine describes them.
fn described(r: &Registers, first: usize, host: &dyn Host) -> Option<Target> {
    let s = &r[first..first + 10];
    // Only what the 3D engine can draw on, which is never in lines, and here not one of several layers either.
    if s[1] != 0 || s[4] != 0 {
        return None;
    }
    let mut like = vec![0; 0x210];
    like[0x200..0x205].copy_from_slice(&[s[8], s[9], s[6], s[7], s[0]]);
    target(&like, host, 0, 0).ok()?
}

/// The source with the same curve as the target, so that the bytes stay the same.
fn like(source: Format, target: Format) -> Format {
    use Format::*;
    let is_curved = matches!(target, Rgba8Srgb | Bgra8Srgb);
    match source {
        Rgba8 | Rgba8Srgb => if is_curved { Rgba8Srgb } else { Rgba8 },
        Bgra8 | Bgra8Srgb => if is_curved { Bgra8Srgb } else { Bgra8 },
        other => other,
    }
}

/// What was drawn on a surface in GPU memory, if anything was.
pub(crate) fn contents(host: &mut dyn Host, at: u64) -> Option<Contents> {
    let place = host.locate(at)?;
    let renderer = host.renderer()?;
    renderer.surface(place).filter(|&kind| kind != Kind::Depth)?;
    renderer.contents(place)
}

/// Copies on the host's GPU if the source was drawn there. `false` if it has to come from memory.
pub(super) fn copy(r: &Registers, host: &mut dyn Host) -> bool {
    let (Some(from), Some(to)) = (described(r, SOURCE, host), described(r, TARGET, host)) else { return false };
    let kind = from.format.kind();
    // Something else may have been drawn there since, as programs use memory again.
    let is_it = |r: &&mut dyn Renderer| r.can_be(from.at, [from.width, from.height], from.format);
    let drawn = host.renderer().filter(is_it).and_then(|renderer| renderer.surface(from.at));
    // Programs copy depth as if it was colors.
    let is_depth = drawn == Some(Kind::Depth);
    if !is_depth && (drawn != Some(kind) || to.format.kind() != kind) || from.at == to.at {
        return false;
    }
    let place: [i64; 4] = std::array::from_fn(|i| r[PLACE + i] as i32 as i64);
    let (left, top) = (place[0].max(0), place[1].max(0));
    let (right, bottom) = ((place[0] + place[2]).min(to.width as i64), (place[1] + place[3]).min(to.height as i64));
    if left >= right || top >= bottom {
        return true;
    }
    let number = |at: usize| fixed(r, at) as f64 / (1u64 << 32) as f64;
    let step = [number(STEP), number(STEP + 2)];
    // The same as for copies in memory: the middle of the first pixel, unless the corner is asked for.
    let half = if r[FILTER] & 1 != 0 { 0.0 } else { 0.5 };
    let start = [number(START) + step[0] * half, number(START + 2) + step[1] * half];
    let numbers = [start[0], start[1], step[0], step[1], place[0] as f64, place[1] as f64, 0.0, 0.0];
    let setup = numbers.iter().flat_map(|&v| (v as f32).to_le_bytes()).collect();
    // Hosts do not mix floats of 32 bits.
    let is_wide = matches!(from.format, Format::R32Float | Format::Rg32Float | Format::Rgba32Float);
    let is_smooth = r[FILTER] >> 4 & 1 != 0 && kind == Kind::Float && !is_wide && !is_depth;
    let key = TextureKey {
        at: from.at,
        width: from.width,
        height: from.height,
        format: if is_depth { Format::Depth } else { like(from.format, to.format) },
        levels: 1,
        layers: 1,
        is_volume: false,
    };
    let sampler = Sampler {
        wrap: [Wrap::Clamp; 3],
        border: Border::Transparent,
        linear_magnify: true,
        linear_minify: true,
        linear_levels: None,
        levels: [0, 0],
        compare: Compare::Always,
        anisotropy: 1,
    };
    let state = State {
        topology: Topology::Triangles,
        colors: if is_depth { Vec::new() } else { vec![ColorState { blend: None, mask: 15 }] },
        cull: None,
        front_is_clockwise: false,
        bias: None,
    };
    let Some(renderer) = host.renderer() else { return false };
    renderer.draw(Draw {
        program: match (is_depth, is_smooth) {
            (true, _) => depth(),
            (_, true) => smooth(),
            _ => exact(kind),
        },
        state,
        targets: if is_depth { Vec::new() } else { vec![Some(to)] },
        size: [to.width, to.height],
        depth: is_depth.then_some(Depth { at: to.at, compare: Compare::Always, write: true, stencil: None }),
        area: [left, top, right - left, bottom - top].map(|v| v as u32),
        blend_constant: [0.0; 4],
        setup,
        constants: Vec::new(),
        textures: vec![(key, sampler)],
        storage: Vec::new(),
        images: Vec::new(),
        vertices: Default::default(),
        instanced: 0,
        rows: Vec::new(),
        instances: 1,
        counted: None,
        indices: crate::render::numbers(&[0, 1, 2]),
        group: 0,
    });
    true
}
