// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/rife/pictures.wgsl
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

// Makes the small copies of pictures, and the new picture out of the whole ones.

struct Numbers {
    size: vec2u,
    time: f32,
}

@group(0) @binding(0) var smooth_sampler: sampler;
@group(0) @binding(1) var before: texture_2d<f32>;
@group(0) @binding(2) var after: texture_2d<f32>;
@group(0) @binding(3) var<uniform> numbers: Numbers;
@group(0) @binding(4) var<storage, read> way: array<vec4f>;
@group(0) @binding(5) var<storage, read> mask: array<f32>;

struct Corner {
    @builtin(position) place: vec4f,
    @location(0) at: vec2f,
}

@vertex
fn vertex(@builtin(vertex_index) i: u32) -> Corner {
    let at = vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0;
    return Corner(vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), at);
}

@fragment
fn shrink(in: Corner) -> @location(0) vec4f {
    // Each sample is the mean of up to four pixels, and there are as many as it takes to see all.
    let step = vec2f(dpdx(in.at.x), dpdy(in.at.y));
    let count = vec2i(clamp(ceil(step * vec2f(textureDimensions(before)) / 2.0 - 0.05), vec2f(1.0), vec2f(6.0)));
    var sum = vec4f(0.0);
    for (var y = 0; y < count.y; y++) {
        for (var x = 0; x < count.x; x++) {
            let part = (vec2f(f32(x), f32(y)) + 0.5) / vec2f(count) - 0.5;
            sum += textureSampleLevel(before, smooth_sampler, in.at + part * step, 0.0);
        }
    }
    return sum / f32(count.x * count.y);
}

@fragment
fn blend(in: Corner) -> @location(0) vec4f {
    let last = vec2f(numbers.size - 1u);
    let at = clamp(in.at * vec2f(numbers.size) - 0.5, vec2f(0.0), last);
    let low = vec2u(at);
    let high = min(low + 1u, numbers.size - 1u);
    let part = at - vec2f(low);
    let a = low.y * numbers.size.x + low.x;
    let b = low.y * numbers.size.x + high.x;
    let c = high.y * numbers.size.x + low.x;
    let d = high.y * numbers.size.x + high.x;
    let ways = mix(mix(way[a], way[b], part.x), mix(way[c], way[d], part.x), part.y) / vec4f(vec4u(numbers.size, numbers.size));
    let covered = mix(mix(mask[a], mask[b], part.x), mix(mask[c], mask[d], part.x), part.y);
    let one = textureSampleLevel(before, smooth_sampler, in.at + ways.xy, 0.0).rgb;
    let two = textureSampleLevel(after, smooth_sampler, in.at + ways.zw, 0.0).rgb;
    return vec4f(mix(two, one, 1.0 / (1.0 + exp(-covered))), 1.0);
}
