// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/views.wgsl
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

// Puts the layer of a debug view on a picture.

@group(0) @binding(0) var layer: texture_2d<f32>;

@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment fn over(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return textureLoad(layer, vec2u(at.xy), 0);
}

// From black over blue, green and yellow to white, for things that were drawn up to ten times.
@fragment fn heat(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let much = saturate(textureLoad(layer, vec2u(at.xy), 0).r / 10.0);
    let color = vec3f(smoothstep(0.35, 0.6, much), smoothstep(0.1, 0.6, much) - 0.7 * smoothstep(0.6, 0.85, much), smoothstep(0.0, 0.15, much) - smoothstep(0.2, 0.5, much));
    return vec4f(mix(color, vec3f(1.0), smoothstep(0.85, 1.0, much)), 1.0);
}
