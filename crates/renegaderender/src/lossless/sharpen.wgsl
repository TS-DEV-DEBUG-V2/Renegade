// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lossless/sharpen.wgsl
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

// Makes what the network found exact. It knows well where things go, but only to a good part of a pixel, which blurs every edge.
// Here the pictures themselves have the last word.

struct Numbers {
    time: f32,
    // The size of a pixel of the pictures.
    texel_x: f32,
    texel_y: f32,
    // How much smaller the pictures for the network are.
    scale: f32,
    // How many pixels make one of a picture with 720 rows, on which everything here is tuned.
    unit: f32,
    unused: vec3u,
}

@group(0) @binding(0) var<uniform> u: Numbers;
@group(0) @binding(1) var mixes: sampler;
@group(0) @binding(2) var before: texture_2d<f32>;
@group(0) @binding(3) var after: texture_2d<f32>;
// Both opinions of the network: where to look in the picture before, and in the new one.
@group(0) @binding(4) var one: texture_2d<f32>;
@group(0) @binding(5) var other: texture_2d<f32>;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = vec2f(f32(index << 1u & 2u), f32(index & 2u));
    return Vertex(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

fn is_inside(at: vec2f) -> bool { return all(clamp(at, vec2f(), vec2f(1.0)) == at); }

const AROUND = array(
    vec2f(), vec2f(2.0, 2.0), vec2f(-2.0, 2.0), vec2f(2.0, -2.0), vec2f(-2.0, -2.0),
    vec2f(4.0, 0.0), vec2f(-4.0, 0.0), vec2f(0.0, 4.0), vec2f(0.0, -4.0),
);

// How different both pictures are around a place, if things move this many pixels from one to the other.
fn difference(at: vec2f, way: vec2f, unknown: f32) -> f32 {
    const MOST = 0.5;
    let texel = vec2f(u.texel_x, u.texel_y);
    let start = at - way * u.time * texel;
    let end = at + way * (1.0 - u.time) * texel;
    var all = AROUND;
    let middle = textureSampleLevel(before, mixes, start, 0.0).rgb;
    var sum = 0.0;
    var weights = 0.0;
    for (var i = 0; i < 9; i++) {
        let by = all[i] * u.unit * texel;
        let a = textureSampleLevel(before, mixes, start + by, 0.0).rgb;
        let b = textureSampleLevel(after, mixes, end + by, 0.0).rgb;
        // What has another color is likely to be another thing.
        let weight = exp(-dot(abs(a - middle), vec3f(4.0))) + 0.04;
        let off = select(unknown, min(dot(abs(a - b), vec3f(1.0)), MOST), is_inside(start + by) && is_inside(end + by));
        sum += off * weight;
        weights += weight;
    }
    return sum / weights;
}

// The network tells half of the way for each side.
fn way_of(found: vec4f) -> vec2f { return (found.zw - found.xy) * u.scale; }

// Ways that are not what the network says have to be better.
const EACH_PIXEL = 0.0012;
// What a place counts that only one of the pictures has: a lot in general, but little for a way that comes from further inside.
const UNKNOWN = 0.12;
const OUTSIDE = 0.05;
// How far to look for the ways of others.
const WIDE_COST = 0.005;
const WIDE_NEAR = 40.0;
const WIDE_FAR = 100.0;
// How much both pictures may differ until the network knows better.
const SURE = 0.15;
const UNSURE = 0.45;

// The way, and how sure it is.
@fragment fn refine(in: Vertex) -> @location(0) vec4f {
    let size = 1.0 / vec2f(textureDimensions(one));
    let own = way_of(textureSampleLevel(one, mixes, in.uv, 0.0));
    var best = round(own);
    var unknown = UNKNOWN;
    var least = difference(in.uv, best, unknown) + distance(best, own) / u.unit * EACH_PIXEL;
    // Things next to it may have another way, and one of both is right at an edge.
    var next = array(vec2f(1.5, 0.0), vec2f(-1.5, 0.0), vec2f(0.0, 1.5), vec2f(0.0, -1.5));
    for (var i = 0; i < 6; i++) {
        var way = vec2f();
        if (i < 4) { way = round(way_of(textureSampleLevel(one, mixes, in.uv + next[i] * size, 0.0))); }
        if (i == 4) { way = round(way_of(textureSampleLevel(other, mixes, in.uv, 0.0))); }
        if (all(way == best)) { continue; }
        let cost = difference(in.uv, way, unknown) + distance(way, own) / u.unit * EACH_PIXEL;
        if (cost < least) { best = way; least = cost; }
    }
    // The network never sees what comes in from the sides. That mostly moves like what is further inside.
    let texel = vec2f(u.texel_x, u.texel_y);
    let reach = abs(own) + 24.0 * u.unit;
    let to_side = min(in.uv, 1.0 - in.uv) / texel;
    if (any(to_side < reach)) {
        let inwards = select(vec2f(), sign(0.5 - in.uv), to_side < reach);
        for (var far = 12.0; far < 200.0; far *= 1.7) {
            let by = inwards * far * u.unit * texel;
            let way = round(way_of(textureSampleLevel(one, mixes, in.uv + by, 0.0)));
            if (all(way == best) && unknown == OUTSIDE) { continue; }
            let cost = difference(in.uv, way, OUTSIDE) + far * 0.0001;
            if (cost < least) { best = way; least = cost; unknown = OUTSIDE; }
        }
    }
    var last = round(own);
    // Things that repeat, like bricks, can be mistaken for the one next to them. Those around know better.
    for (var i = 0; i < 8; i++) {
        let far = select(WIDE_NEAR, WIDE_FAR, i > 3);
        let way = round(way_of(textureSampleLevel(one, mixes, in.uv + next[i % 4] / 1.5 * far * u.unit * texel, 0.0)));
        if (all(way == best) || all(way == last)) { continue; }
        last = way;
        let cost = difference(in.uv, way, unknown) + WIDE_COST;
        if (cost < least) { best = way; least = cost; }
    }
    for (var step = u.unit; step >= 0.25; step *= 0.5) {
        let start = best;
        for (var i = 0; i < 4; i++) {
            let way = start + next[i] / 1.5 * step;
            let cost = difference(in.uv, way, unknown) + distance(way, own) / u.unit * EACH_PIXEL;
            if (cost < least) { best = way; least = cost; }
        }
    }
    return vec4f(best, least, 1.0);
}

// Things move as a whole. Next to something plain a wrong way fits as well as the right one, so that thin lines would be lost:
// a way has to go with those around it too. `one` is what was refined.
@fragment fn agree(in: Vertex) -> @location(0) vec4f {
    let most = vec2i(textureDimensions(one)) - 1;
    var near: array<vec4f, 17>;
    let place = vec2i(in.position.xy);
    near[16] = textureLoad(one, place, 0);
    for (var i = 0; i < 16; i++) {
        // Two rings.
        let angle = (f32(i % 8) + f32(i / 8) * 0.5) * 0.785398;
        let by = vec2i(round(vec2f(cos(angle), sin(angle)) * select(NEAR_RING, FAR_RING, i > 7)));
        near[i] = textureLoad(one, clamp(place + by, vec2i(), most), 0);
    }
    var best = near[16];
    var least = 1e9;
    for (var i = 16; i >= 0; i--) {
        var apart = 0.0;
        for (var j = 0; j < 17; j++) { apart += min(distance(near[i].xy, near[j].xy) / u.unit, LIMIT); }
        apart *= TOGETHER / 17.0;
        // In most places all are the same.
        if (i == 16 && apart < 0.0005) { return near[16]; }
        if (all(near[i].xy == best.xy) && i != 16) { continue; }
        // Nothing can make up for that any more.
        if (apart >= least) { continue; }
        let off = difference(in.uv, near[i].xy, OUTSIDE);
        if (off + apart < least) { best = vec4f(near[i].xy, off, 1.0); least = off + apart; }
    }
    return best;
}

const NEAR_RING = 6.0;
const FAR_RING = 20.0;
const LIMIT = 6.0;
const TOGETHER = 0.06;

// The way in the middle of those around it. `one` is what was refined.
@fragment fn calm(in: Vertex) -> @location(0) vec4f {
    let most = vec2i(textureDimensions(one)) - 1;
    var near: array<vec4f, 9>;
    for (var i = 0; i < 9; i++) {
        near[i] = textureLoad(one, clamp(vec2i(in.position.xy) + vec2i(i % 3 - 1, i / 3 - 1), vec2i(), most), 0);
    }
    var best = near[4];
    var least = 1e9;
    for (var i = 0; i < 9; i++) {
        var apart = near[i].z * 9.0;
        for (var j = 0; j < 9; j++) { apart += min(distance(near[i].xy, near[j].xy) / u.unit, 4.0); }
        if (apart < least) { best = near[i]; least = apart; }
    }
    return best;
}

// Here `one` is what was refined, and `other` the picture that the network made.
@fragment fn finish(in: Vertex) -> @location(0) vec4f {
    let texel = vec2f(u.texel_x, u.texel_y);
    let made = textureSampleLevel(other, mixes, in.uv, 0.0).rgb;
    let size = vec2f(textureDimensions(one));
    let at = in.uv * size - 0.5;
    let first = vec2i(floor(at));
    let part = at - floor(at);
    var sum = vec4f();
    for (var i = 0; i < 4; i++) {
        let by = vec2i(i % 2, i / 2);
        let found = textureLoad(one, clamp(first + by, vec2i(), vec2i(size) - 1), 0);
        let start = in.uv - found.xy * u.time * texel;
        let end = in.uv + found.xy * (1.0 - u.time) * texel;
        let near = abs(1.0 - f32(by.x) - part.x) * abs(1.0 - f32(by.y) - part.y) + 0.001;
        let a = textureSampleLevel(before, mixes, start, 0.0).rgb;
        let b = textureSampleLevel(after, mixes, end, 0.0).rgb;
        // At the sides only one of them has it.
        if (is_inside(start) != is_inside(end)) {
            sum += vec4f(select(b, a, is_inside(start)), 1.0) * near;
            continue;
        }
        let sure = 1.0 - smoothstep(SURE, UNSURE, max(found.z, dot(abs(a - b), vec3f(0.5))));
        let weight = near * sure;
        sum += vec4f(mix(a, b, u.time), 1.0) * weight;
    }
    return vec4f(mix(made, sum.rgb / max(sum.w, 1e-4), min(sum.w, 1.0)), 1.0);
}
