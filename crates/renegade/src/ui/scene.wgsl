// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/scene.wgsl
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

struct Scene {
    size: vec2f,
    time: f32,
    // From 0, nothing, to 1, all of it.
    reveal: f32,
    // The color of the light, and how bright it is.
    tint: vec4f,
    // Center, age and strength of the last wave.
    wave: vec4f,
}
@group(0) @binding(0) var<uniform> u: Scene;

@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn hash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let top = mix(hash(i), hash(i + vec2f(1.0, 0.0)), s.x);
    let bottom = mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), s.x);
    return mix(top, bottom, s.y);
}

fn layers(at: vec2f) -> f32 {
    var p = at;
    var sum = 0.0;
    var weight = 0.5;
    for (var i = 0; i < 4; i++) {
        sum += noise(p) * weight;
        p = mat2x2f(1.6, 1.2, -1.2, 1.6) * p + 7.3;
        weight *= 0.5;
    }
    return sum;
}

@fragment fn fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let night = vec3f(0.043, 0.039, 0.051);
    let p = position.xy / u.size.y;
    let wide = u.size.x / u.size.y;
    // The wave bends what is behind it.
    let away = position.xy - u.wave.xy;
    let far = length(away) / u.size.y;
    let edge = far - u.wave.z * 1.7;
    let ring = exp(-edge * edge * 900.0) * u.wave.w * exp(-u.wave.z * 2.2);
    let q = p * 1.35 + normalize(away + 0.001) * ring * 0.12;

    let bend = vec2f(layers(q + u.time * 0.05), layers(q + vec2f(5.2, 1.3) - u.time * 0.04));
    let smoke = layers(q + bend * 2.1 + vec2f(u.time * 0.03, 0.0));
    let veins = pow(1.0 - abs(smoke * 2.0 - 0.95), 6.0);
    // Light comes from the top right, and the rest stays quiet for the text on it.
    let near = smoothstep(1.35, 0.0, distance(p, vec2f(wide * 0.86, 0.12)) / (0.55 + wide * 0.35));
    let light = mix(0.42, 1.0, near);
    let body = smoothstep(0.32, 0.85, smoke);
    var color = night + u.tint.rgb * (body * 0.72 + veins * 0.34) * light * light * u.tint.a;
    color += u.tint.rgb * 0.07 * light;
    let shown = smoothstep(0.0, 0.25, u.reveal * 2.4 - far);
    color = mix(night * 0.4, color, shown);
    color += mix(u.tint.rgb, vec3f(1.0, 0.75, 0.6), 0.4) * ring * 0.8;
    // Hides the steps between dark colors.
    color += (hash(position.xy) - 0.5) / 180.0;
    return vec4f(color, 1.0);
}
