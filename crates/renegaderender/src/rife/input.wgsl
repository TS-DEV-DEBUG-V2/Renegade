// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/rife/input.wgsl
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

// What a block looks at: both pictures, moved as far as is known already, the time, the mask, and the ways. All of it is
// made smaller at once.

struct Numbers {
    size: vec2u,
    time: f32,
}

struct Block {
    scale: u32,
    is_first: u32,
    groups: u32,
}

@group(0) @binding(0) var<uniform> numbers: Numbers;
@group(0) @binding(1) var<uniform> block: Block;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var before: texture_2d<f32>;
@group(0) @binding(4) var after: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> way: array<vec4f>;
@group(0) @binding(6) var<storage, read> mask: array<f32>;
@group(0) @binding(7) var<storage, read_write> made: array<vec4f>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = numbers.size / block.scale;
    if any(id.xy >= size) {
        return;
    }
    // The four pixels in the middle of what becomes one.
    let count = min(block.scale, 2u);
    let first = id.xy * block.scale + (block.scale - count) / 2u;
    var one = vec3f(0.0);
    var two = vec3f(0.0);
    var covered = 0.0;
    var ways = vec4f(0.0);
    for (var y = 0u; y < count; y++) {
        for (var x = 0u; x < count; x++) {
            let at = first + vec2u(x, y);
            var here = vec4f(0.0);
            if block.is_first == 0u {
                let place = at.y * numbers.size.x + at.x;
                here = way[place];
                covered += mask[place];
            }
            let middle = vec2f(at) + 0.5;
            let whole = vec2f(numbers.size);
            one += textureSampleLevel(before, smooth_sampler, (middle + here.xy) / whole, 0.0).rgb;
            two += textureSampleLevel(after, smooth_sampler, (middle + here.zw) / whole, 0.0).rgb;
            ways += here;
        }
    }
    let part = 1.0 / f32(count * count);
    let place = (id.y * size.x + id.x) * block.groups;
    made[place] = vec4f(one, two.r) * part;
    made[place + 1u] = vec4f(two.gb * part, numbers.time, covered * part);
    if block.is_first == 0u {
        made[place + 2u] = ways * part / f32(block.scale);
    }
}
