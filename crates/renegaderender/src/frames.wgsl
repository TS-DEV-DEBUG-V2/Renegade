// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/present.wgsl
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

// Takes the part of a picture that is shown, and mixes two of them. What follows motion is in `motion.wgsl`.

struct Numbers {
    // Where the part to take starts, and its size, which is negative if it is mirrored.
    part: vec4f,
    // From 0, the picture before, to 1, the new one.
    time: f32,
}

@group(0) @binding(0) var<uniform> u: Numbers;
@group(0) @binding(1) var mixes: sampler;
@group(0) @binding(2) var before: texture_2d<f32>;
@group(0) @binding(3) var after: texture_2d<f32>;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = vec2f(f32(index << 1u & 2u), f32(index & 2u));
    return Vertex(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@fragment fn take(in: Vertex) -> @location(0) vec4f {
    return vec4f(textureSampleLevel(before, mixes, u.part.xy + in.uv * u.part.zw, 0.0).rgb, 1.0);
}

@fragment fn between(in: Vertex) -> @location(0) vec4f {
    let earlier = textureSampleLevel(before, mixes, in.uv, 0.0).rgb;
    let later = textureSampleLevel(after, mixes, in.uv, 0.0).rgb;
    return vec4f(mix(earlier, later, u.time), 1.0);
}
