// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/motion.wgsl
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

// Finds out where every pixel of two pictures goes, and pushes them to a moment between both. Every pixel has to go somewhere, so
// that something small before a plain wall cannot be mistaken for the wall.

struct Numbers {
    // The size of a pixel of what is compared.
    texel: vec2f,
    level: f32,
    // 0 if ways belong to pixels of the picture before, and 1 if to those of the new one. Ways always go from before to new.
    side: f32,
    time: f32,
    // How far to search at first, in pixels.
    reach: i32,
    unused: vec2u,
}

@group(0) @binding(0) var<uniform> u: Numbers;
@group(0) @binding(1) var mixes: sampler;
@group(0) @binding(2) var before: texture_2d<f32>;
@group(0) @binding(3) var after: texture_2d<f32>;
// Ways as part of the picture's size.
@group(0) @binding(4) var ways: texture_2d<f32>;
@group(0) @binding(5) var others: texture_2d<f32>;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex fn vertex(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = vec2f(f32(index << 1u & 2u), f32(index & 2u));
    return Vertex(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@fragment fn half(in: Vertex) -> @location(0) vec4f {
    return textureSampleLevel(before, mixes, in.uv, 0.0);
}

fn is_inside(at: vec2f) -> bool { return all(clamp(at, vec2f(), vec2f(1.0)) == at); }

fn color(is_after: bool, at: vec2f) -> vec3f {
    if (is_after) { return textureSampleLevel(after, mixes, at, u.level).rgb; }
    return textureSampleLevel(before, mixes, at, u.level).rgb;
}

fn load(at: vec2i) -> vec4f {
    return textureLoad(ways, clamp(at, vec2i(0), vec2i(textureDimensions(ways)) - 1), 0);
}

const AROUND = array(
    vec2f(), vec2f(1.0, 1.0), vec2f(-1.0, 1.0), vec2f(1.0, -1.0), vec2f(-1.0, -1.0),
    vec2f(2.0, 0.0), vec2f(-2.0, 0.0), vec2f(0.0, 2.0), vec2f(0.0, -2.0),
    vec2f(4.0, 2.0), vec2f(-2.0, 4.0), vec2f(2.0, -4.0), vec2f(-4.0, -2.0),
);

// The surroundings of a pixel. All of them count the same: what stands out of a plain wall is found by what is around it.
var<private> own: array<vec3f, 13>;

fn look_around(at: vec2f) {
    let is_after = u.side > 0.5;
    var all = AROUND;
    for (var i = 0; i < 13; i++) { own[i] = color(is_after, at + all[i] * u.texel); }
}

fn difference(at: vec2f, way: vec2f) -> f32 {
    // Whatever cannot be seen is neither right nor wrong.
    const UNKNOWN = 0.12;
    // One wrong place must not spoil the others.
    const MOST = 0.25;
    let is_after = u.side > 0.5;
    let to = at + select(way, -way, is_after);
    var all = AROUND;
    var sum = 0.0;
    for (var i = 0; i < 13; i++) {
        let place = to + all[i] * u.texel;
        var off = UNKNOWN;
        if (is_inside(place)) {
            off = min(dot(abs(color(!is_after, place) - own[i]), vec3f(1.0)), MOST);
        }
        sum += off;
    }
    return sum / 13.0;
}

// Ways that are longer than needed have to be better.
const EACH_PIXEL = 0.001;

@fragment fn search(in: Vertex) -> @location(0) vec4f {
    look_around(in.uv);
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
    let place = vec2i(in.uv * vec2f(textureDimensions(ways)));
    let middle = load(place).xy;
    var next = array(vec2i(), vec2i(1, 0), vec2i(-1, 0), vec2i(0, 1), vec2i(0, -1));
    for (var i = 0; i < 5; i++) {
        let way = load(place + next[i]).xy;
        let cost = difference(in.uv, way) + length((way - middle) / u.texel) * EACH_PIXEL;
        if (cost < least) { best = way; least = cost; }
    }
    for (var size = 1.0; size >= 0.25; size *= 0.5) {
        let start = best;
        for (var i = 1; i < 5; i++) {
            let way = start + vec2f(next[i]) * size * u.texel;
            let cost = difference(in.uv, way) + length((way - middle) / u.texel) * EACH_PIXEL;
            if (cost < least) { best = way; least = cost; }
        }
    }
    return vec4f(best, 0.0, 1.0);
}

// Things move as a whole: takes over the way of a neighbour if that fits as well. Those next to it mostly found the same, so it
// asks some that are further away.
@fragment fn agree(in: Vertex) -> @location(0) vec4f {
    const TOGETHER = 0.008;
    const FAR = 3.0;
    look_around(in.uv);
    let place = vec2i(in.position.xy);
    var near: array<vec2f, 9>;
    var weights: array<f32, 9>;
    for (var i = 0; i < 9; i++) {
        let by = vec2i(i % 3 - 1, i / 3 - 1);
        near[i] = load(place + by * 6).xy;
        weights[i] = exp(-dot(abs(color(u.side > 0.5, in.uv + vec2f(by) * 2.0 * u.texel) - own[0]), vec3f(4.0)));
    }
    var best = near[4];
    var least = 1e9;
    for (var i = 0; i < 9; i++) {
        var apart = 0.0;
        for (var j = 0; j < 9; j++) { apart += min(length((near[i] - near[j]) / u.texel), FAR) * weights[j]; }
        let cost = difference(in.uv, near[i]) + apart / 9.0 * TOGETHER;
        if (cost < least) { best = near[i]; least = cost; }
    }
    return vec4f(best, 0.0, 1.0);
}

// How most of the picture moves, and how much of it has nothing to do with the one before.
@fragment fn whole(in: Vertex) -> @location(0) vec4f {
    const SIZE = vec2i(24, 14);
    var sum = vec2f();
    var cut = 0.0;
    for (var y = 0; y < SIZE.y; y++) {
        for (var x = 0; x < SIZE.x; x++) {
            let at = (vec2f(vec2i(x, y)) + 0.5) / vec2f(SIZE);
            let way = textureSampleLevel(ways, mixes, at, 0.0).xy;
            look_around(at);
            sum += way;
            cut += smoothstep(0.08, 0.24, difference(at, way));
        }
    }
    return vec4f(sum, cut, 0.0) / f32(SIZE.x * SIZE.y);
}

fn is_sure(at: vec2f, way: vec2f) -> bool {
    let to = at + select(way, -way, u.side > 0.5);
    let back = textureSampleLevel(others, mixes, to, 0.0).xy;
    return is_inside(to) && length((back - way) / u.texel) < 4.0;
}

// Whether both pictures tell the same. What only one of them has goes with its surroundings.
@fragment fn check(in: Vertex) -> @location(0) vec4f {
    let way = load(vec2i(in.position.xy)).xy;
    if (is_sure(in.uv, way)) { return vec4f(way, 1.0, 1.0); }
    let is_after = u.side > 0.5;
    let middle = color(is_after, in.uv);
    // What is hidden soon, or was, is behind what hides it, and so mostly goes with the rest of the picture.
    var rest = vec2f();
    for (var i = 0; i < 16; i++) { rest += textureSampleLevel(ways, mixes, (vec2f(vec2i(i % 4, i / 4)) + 0.5) / 4.0, 0.0).xy / 16.0; }
    var best = way;
    var least = 1e9;
    for (var size = 2.0; size <= 48.0; size *= 1.8) {
        for (var i = 0; i < 8; i++) {
            let angle = f32(i) * 0.785398 + size;
            let at = in.uv + vec2f(cos(angle), sin(angle)) * size * u.texel;
            if (!is_inside(at)) { continue; }
            let next = textureSampleLevel(ways, mixes, at, 0.0).xy;
            if (!is_sure(at, next)) { continue; }
            let cost = dot(abs(color(is_after, at) - middle), vec3f(1.0)) + size * 0.006 + min(length((next - rest) / u.texel), 12.0) * 0.012;
            if (cost < least) { best = next; least = cost; }
        }
    }
    return vec4f(best, 0.0, 1.0);
}

// The way in the middle of those around it, so that single wrong ones go away and edges stay.
@fragment fn calm(in: Vertex) -> @location(0) vec4f {
    var near: array<vec4f, 9>;
    for (var i = 0; i < 9; i++) { near[i] = load(vec2i(in.position.xy) + vec2i(i % 3 - 1, i / 3 - 1)); }
    var best = near[4];
    var least = 1e9;
    for (var i = 0; i < 9; i++) {
        var apart = 0.0;
        for (var j = 0; j < 9; j++) { apart += distance(near[i].xy, near[j].xy); }
        if (apart < least) { best = near[i]; least = apart; }
    }
    return vec4f(best.xy, near[4].z, 1.0);
}

struct Piece {
    @builtin(position) position: vec4f,
    // The way, which picture it is from, and whether both have it.
    @location(0) @interpolate(flat) way: vec4f,
}

// Every pixel becomes a small square where it is at that time.
@vertex fn push(@builtin(vertex_index) index: u32) -> Piece {
    let size = textureDimensions(ways);
    let number = index / 6u;
    let place = vec2u(number % size.x, number / size.x);
    let way = textureLoad(ways, place, 0);
    let most = textureLoad(others, vec2i(), 0).xy;
    let corner = array(vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0), vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0));
    let at = (vec2f(place) + 0.5 + (corner[index % 6u] - 0.5) * 1.2) / vec2f(size) + way.xy * (u.time - u.side);
    // What does not move like the rest is before it.
    let apart = length((way.xy - most) / u.texel);
    let depth = 0.5 * (1.0 - way.z) + 0.45 / (1.0 + apart * 0.2);
    return Piece(vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, depth, 1.0), vec4f(way.xy, u.side, way.z + 1.0));
}

@fragment fn pushed(in: Piece) -> @location(0) vec4f { return in.way; }

// Here `ways` is what was pushed, and `others` is about the whole.
@fragment fn between(in: Vertex) -> @location(0) vec4f {
    let still_before = textureSampleLevel(before, mixes, in.uv, 0.0).rgb;
    let still_after = textureSampleLevel(after, mixes, in.uv, 0.0).rgb;
    let whole = textureLoad(others, vec2i(), 0);
    // Another scene.
    if (whole.z > 0.45) { return vec4f(still_before, 1.0); }
    let at = in.uv * vec2f(textureDimensions(ways)) - 0.5;
    let first = vec2i(floor(at));
    let part = at - floor(at);
    var sum = vec4f();
    for (var i = 0; i < 4; i++) {
        let by = vec2i(i % 2, i / 2);
        let way = load(first + by);
        let weight = abs(1.0 - f32(by.x) - part.x) * abs(1.0 - f32(by.y) - part.y);
        if (way.w > 0.0) { sum += vec4f(moved(in.uv, way), 1.0) * (weight + 0.001); }
    }
    if (sum.w == 0.0) {
        // Nothing came here. It is behind something, so the surroundings that go with most of the picture know best.
        var least = 1e9;
        var best = vec4f(whole.xy, 0.0, 1.0);
        for (var size = 2.0; size <= 24.0; size *= 1.8) {
            for (var i = 0; i < 8; i++) {
                let angle = f32(i) * 0.785398 + size;
                let way = load(vec2i(at + vec2f(cos(angle), sin(angle)) * size));
                let cost = length((way.xy - whole.xy) / u.texel) + size;
                if (way.w > 0.0 && cost < least) { best = way; least = cost; }
            }
        }
        sum = vec4f(moved(in.uv, vec4f(best.xy, step(0.5, u.time), 1.0)), 1.0);
    }
    // Texts and signs on the glass do not move with what is behind them.
    // Single pixels can be the same by chance.
    var change = length(still_before - still_after);
    let near = 3.0 / vec2f(textureDimensions(before));
    for (var i = 0; i < 4; i++) {
        let place = in.uv + near * vec2f(vec2i(i % 2, i / 2) * 2 - 1);
        let a = textureSampleLevel(before, mixes, place, 0.0).rgb;
        change = max(change, length(a - textureSampleLevel(after, mixes, place, 0.0).rgb));
    }
    let rests = 1.0 - smoothstep(0.002, 0.01, change);
    let made = mix(sum.rgb / sum.w, select(still_before, still_after, u.time > 0.5), news(in.uv));
    return vec4f(mix(made, still_after, rests), 1.0);
}

// How much of what is around a place is only in one of the pictures. Next to something that moves that is a narrow strip, but a
// window that opens has it everywhere. It did not come from somewhere, so moving it would only tear it apart.
fn news(at: vec2f) -> f32 {
    let size = vec2f(textureDimensions(ways));
    var lost = 0.0;
    for (var i = 0; i < 20; i++) {
        let angle = f32(i) * 2.399963;
        let place = at + vec2f(cos(angle), sin(angle)) * sqrt(f32(i) + 0.5) * 9.0 / size;
        let way = load(vec2i(place * size));
        let start = place - way.xy * u.time;
        let to = place + way.xy * (1.0 - u.time);
        if (!is_inside(start) || !is_inside(to)) { continue; }
        let earlier = textureSampleLevel(before, mixes, start, 0.0).rgb;
        let later = textureSampleLevel(after, mixes, to, 0.0).rgb;
        lost += select(smoothstep(0.12, 0.35, length(earlier - later)), 1.0, way.w < 1.5);
    }
    return smoothstep(0.22, 0.42, lost / 20.0);
}

// The color of something on its way.
fn moved(at: vec2f, way: vec4f) -> vec3f {
    let start = at - way.xy * u.time;
    let to = at + way.xy * (1.0 - u.time);
    let earlier = textureSampleLevel(before, mixes, start, 0.0).rgb;
    let later = textureSampleLevel(after, mixes, to, 0.0).rgb;
    // At the sides, only one of them has it.
    if (!is_inside(to)) { return earlier; }
    if (!is_inside(start)) { return later; }
    if (way.w < 1.5) { return select(earlier, later, way.z > 0.5); }
    let doubt = smoothstep(0.25, 0.7, length(earlier - later));
    return mix(mix(earlier, later, u.time), select(later, earlier, u.time < 0.5), doubt);
}
