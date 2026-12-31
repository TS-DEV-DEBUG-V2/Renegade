// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/rife/update.wgsl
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

// Adds what a block found to the ways and the mask. It comes in fours, which are the pixels of a picture of twice the size.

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
@group(0) @binding(2) var<storage, read> found: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> way: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> mask: array<f32>;

const FOUND = 6u;

struct Value {
    way: vec4f,
    mask: f32,
}

fn value(at: vec2u, columns: u32) -> Value {
    let start = (at.y / 2u * columns + at.x / 2u) * FOUND;
    let i = (at.y % 2u) * 2u + at.x % 2u;
    return Value(vec4f(found[start][i], found[start + 1u][i], found[start + 2u][i], found[start + 3u][i]), found[start + 4u][i]);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= numbers.size) {
        return;
    }
    let size = numbers.size / block.scale;
    let columns = size.x / 2u;
    let at = clamp((vec2f(id.xy) + 0.5) / f32(block.scale) - 0.5, vec2f(0.0), vec2f(size - 1u));
    let low = vec2u(at);
    let high = min(low + 1u, size - 1u);
    let part = at - vec2f(low);
    let a = value(low, columns);
    let b = value(vec2u(high.x, low.y), columns);
    let c = value(vec2u(low.x, high.y), columns);
    let d = value(high, columns);
    let new_way = mix(mix(a.way, b.way, part.x), mix(c.way, d.way, part.x), part.y) * f32(block.scale);
    let new_mask = mix(mix(a.mask, b.mask, part.x), mix(c.mask, d.mask, part.x), part.y);
    let place = id.y * numbers.size.x + id.x;
    if block.is_first != 0u {
        way[place] = new_way;
        mask[place] = new_mask;
    } else {
        way[place] += new_way;
        mask[place] += new_mask;
    }
}
