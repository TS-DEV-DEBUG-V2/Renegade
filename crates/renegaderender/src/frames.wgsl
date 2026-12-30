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

// Makes pictures between two others. First it finds out how things moved, from small pictures to larger ones, and then it takes
// each pixel from where it was before and from where it will be.

struct Numbers {
    // Where the part to take starts, and its size, which is negative if it is mirrored.
    part: vec4f,
    // The size of a pixel of the pictures that are compared.
    texel: vec2f,
    level: f32,
    // From 0, the picture before, to 1, the new one.
    time: f32,
    // How far to search at first, in pixels.
    reach: i32,
    // 0 only mixes.
    follows: u32,
    unused: vec2u,
}

@group(0) @binding(0) var<uniform> u: Numbers;
@group(0) @binding(1) var mixes: sampler;
@group(0) @binding(2) var before: texture_2d<f32>;
@group(0) @binding(3) var after: texture_2d<f32>;
// How far things move from one picture to the other, as part of its size.
@group(0) @binding(4) var motion: texture_2d<f32>;
@group(0) @binding(5) var cut: texture_2d<f32>;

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

@fragment fn brightness(in: Vertex) -> @location(0) vec4f {
    return vec4f(dot(textureSampleLevel(before, mixes, in.uv, 0.0).rgb, vec3f(0.299, 0.587, 0.114)));
}

@fragment fn half(in: Vertex) -> @location(0) vec4f {
    return textureSampleLevel(before, mixes, in.uv, 0.0);
}

fn is_inside(at: vec2f) -> bool { return all(clamp(at, vec2f(), vec2f(1.0)) == at); }

// How different the surroundings of a place are if it moves like this, with the place in the middle of the way.
fn difference(at: vec2f, way: vec2f) -> f32 {
    let start = at - way * 0.5;
    let to = at + way * 0.5;
    var sum = 0.0;
    var count = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            // Between pixels, so that each look is at four of them.
            let next = (vec2f(vec2i(x, y)) * 2.0 + 0.5) * u.texel;
            let a = textureSampleLevel(before, mixes, start + next, u.level).x;
            let b = textureSampleLevel(after, mixes, to + next, u.level).x;
            // There is nothing to see outside.
            let inside = is_inside(start + next) && is_inside(to + next);
            sum += select(0.0, abs(a - b), inside);
            count += f32(inside);
        }
    }
    // Whatever cannot be seen is neither right nor wrong.
    const UNKNOWN = 0.05;
    return (sum + (9.0 - count) * UNKNOWN) / 9.0;
}

@fragment fn search(in: Vertex) -> @location(0) vec4f {
    // Ways that are longer than needed have to be better.
    const EACH_PIXEL = 0.0006;
    var best = vec2f();
    var least = difference(in.uv, best) - 0.002;
    if (u.reach > 0) {
        for (var y = -u.reach; y <= u.reach; y++) {
            for (var x = -u.reach; x <= u.reach; x++) {
                let way = vec2f(vec2i(x, y)) * u.texel;
                let cost = difference(in.uv, way) + length(vec2f(vec2i(x, y))) * EACH_PIXEL;
                if (cost < least) { best = way; least = cost; }
            }
        }
        return vec4f(best, 0.0, 1.0);
    }
    // What was found for this place and those around it in smaller pictures.
    let step = 1.5 / vec2f(textureDimensions(motion));
    let middle = textureSampleLevel(motion, mixes, in.uv, 0.0).xy;
    var around = array(vec2f(), vec2f(1.0, 0.0), vec2f(-1.0, 0.0), vec2f(0.0, 1.0), vec2f(0.0, -1.0));
    for (var i = 0; i < 5; i++) {
        let way = textureSampleLevel(motion, mixes, in.uv + around[i] * step, 0.0).xy;
        let cost = difference(in.uv, way) + length((way - middle) / u.texel) * EACH_PIXEL;
        if (cost < least) { best = way; least = cost; }
    }
    // Then a little to all sides, and at last by less than a pixel.
    for (var size = 1.0; size >= 0.25; size *= 0.5) {
        let start = best;
        for (var i = 0; i < 8; i++) {
            let side = select(vec2f(0.0), vec2f(1.0), vec2(i == 0 || i == 4 || i == 5, i == 1 || i == 4 || i == 6))
                - select(vec2f(0.0), vec2f(1.0), vec2(i == 2 || i == 6 || i == 7, i == 3 || i == 5 || i == 7));
            let way = start + side * size * u.texel;
            let cost = difference(in.uv, way) + length((way - middle) / u.texel) * EACH_PIXEL;
            if (cost < least) { best = way; least = cost; }
        }
    }
    return vec4f(best, 0.0, 1.0);
}

// The way in the middle of those around it, so that single wrong ones go away and edges stay.
@fragment fn calm(in: Vertex) -> @location(0) vec4f {
    let last = vec2i(textureDimensions(motion)) - 1;
    var ways: array<vec2f, 9>;
    for (var i = 0; i < 9; i++) {
        let at = vec2i(in.position.xy) + vec2i(i % 3 - 1, i / 3 - 1);
        ways[i] = textureLoad(motion, clamp(at, vec2i(0), last), 0).xy;
    }
    var best = ways[4];
    var least = 1e9;
    for (var i = 0; i < 9; i++) {
        var sum = 0.0;
        for (var j = 0; j < 9; j++) { sum += distance(ways[i], ways[j]); }
        if (sum < least) { best = ways[i]; least = sum; }
    }
    return vec4f(best, 0.0, 1.0);
}

// How much of the picture has nothing to do with the one before.
@fragment fn compare(in: Vertex) -> @location(0) vec4f {
    const SIZE = vec2i(24, 14);
    var sum = 0.0;
    for (var y = 0; y < SIZE.y; y++) {
        for (var x = 0; x < SIZE.x; x++) {
            let at = (vec2f(vec2i(x, y)) + 0.5) / vec2f(SIZE);
            sum += smoothstep(0.04, 0.12, difference(at, textureSampleLevel(motion, mixes, at, 0.0).xy));
        }
    }
    return vec4f(sum / f32(SIZE.x * SIZE.y));
}

@fragment fn between(in: Vertex) -> @location(0) vec4f {
    let still_before = textureSampleLevel(before, mixes, in.uv, 0.0).rgb;
    let still_after = textureSampleLevel(after, mixes, in.uv, 0.0).rgb;
    if (u.follows == 0u) {
        return vec4f(mix(still_before, still_after, u.time), 1.0);
    }
    // Another scene.
    if (textureLoad(cut, vec2i(), 0).x > 0.45) {
        return vec4f(still_before, 1.0);
    }
    let way = textureSampleLevel(motion, mixes, in.uv, 0.0).xy;
    let start = in.uv - way * u.time;
    let to = in.uv + way * (1.0 - u.time);
    let earlier = textureSampleLevel(before, mixes, start, 0.0).rgb;
    let later = textureSampleLevel(after, mixes, to, 0.0).rgb;
    // Where they do not agree, something was or will be hidden, and two of it would show.
    let doubt = smoothstep(0.08, 0.3, length(earlier - later));
    var moved = mix(mix(earlier, later, u.time), select(later, earlier, u.time < 0.5), doubt);
    // At the sides, only one of them has it.
    let has_earlier = is_inside(start);
    let has_later = is_inside(to);
    if (has_earlier != has_later) {
        moved = select(later, earlier, has_earlier);
    }
    // Texts and signs on the glass do not move with what is behind them.
    // Single pixels can be the same by chance.
    var change = length(still_before - still_after);
    let near = 3.0 / vec2f(textureDimensions(before));
    for (var i = 0; i < 4; i++) {
        let at = in.uv + near * vec2f(vec2i(i % 2, i / 2) * 2 - 1);
        let a = textureSampleLevel(before, mixes, at, 0.0).rgb;
        change = max(change, length(a - textureSampleLevel(after, mixes, at, 0.0).rgb));
    }
    let rests = 1.0 - smoothstep(0.004, 0.02, change);
    return vec4f(mix(moved, still_after, rests), 1.0);
}
