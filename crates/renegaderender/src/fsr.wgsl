// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/fsr.wgsl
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

// AMD FidelityFX Super Resolution 1.0, after AMD's own shaders, which are under the MIT license. The first part makes a
// picture larger and follows its edges, and the second one sharpens the result. This goes after filter.wgsl.

fn luma(color: vec3f) -> f32 { return color.b * 0.5 + color.r * 0.5 + color.g; }

struct Edge { direction: vec2f, length: f32 }

// Which way an edge runs through a pixel, and how clear it is. The pixels are the one above, left, itself, right and below.
fn edge(so_far: Edge, share: f32, above: f32, left: f32, here: f32, right: f32, below: f32) -> Edge {
    let slope = vec2f(right - left, below - above);
    let steps = max(abs(vec2f(right, below) - here), abs(here - vec2f(left, above)));
    let clear = clamp(abs(slope) / max(steps, vec2f(1e-6)), vec2f(), vec2f(1.0));
    return Edge(so_far.direction + slope * share, so_far.length + dot(clear * clear, vec2f(share)));
}

// The places of the 12 pixels around: b c / e f g h / i j k l / n o.
const AROUND = array(
    vec2i(0, -1), vec2i(1, -1), vec2i(-1, 0), vec2i(0, 0), vec2i(1, 0), vec2i(2, 0),
    vec2i(-1, 1), vec2i(0, 1), vec2i(1, 1), vec2i(2, 1), vec2i(0, 2), vec2i(1, 2),
);

@fragment
fn enlarge(in: Vertex) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(picture));
    let at = (part.xy + in.uv * part.zw) * size;
    let step = abs(vec2f(dpdx(at.x), dpdy(at.y)));
    if (max(step.x, step.y) > 0.999) {
        // It does not get larger.
        return colored(textureSampleLevel(picture, smooth_sampler, at / size, 0.0).rgb);
    }
    let first = floor(at - 0.5);
    let inside = at - 0.5 - first;
    var around = AROUND;
    var colors: array<vec3f, 12>;
    var l: array<f32, 12>;
    for (var i = 0; i < 12; i++) {
        colors[i] = at_pixel(vec2i(first) + around[i]);
        l[i] = luma(colors[i]);
    }
    let far = 1.0 - inside;
    var found = edge(Edge(vec2f(), 0.0), far.x * far.y, l[0], l[2], l[3], l[4], l[7]);
    found = edge(found, inside.x * far.y, l[1], l[3], l[4], l[5], l[8]);
    found = edge(found, far.x * inside.y, l[3], l[6], l[7], l[8], l[10]);
    found = edge(found, inside.x * inside.y, l[4], l[7], l[8], l[9], l[11]);
    let squared = dot(found.direction, found.direction);
    var direction = vec2f(1.0, 0.0);
    if (squared >= 1.0 / 32768.0) { direction = found.direction * inverseSqrt(squared); }
    let clear = found.length * 0.5 * found.length * 0.5;
    let stretch = 1.0 / max(abs(direction.x), abs(direction.y));
    let scale = vec2f(1.0 + (stretch - 1.0) * clear, 1.0 - 0.5 * clear);
    let lobe = 0.5 + (0.21 - 0.5) * clear;
    let end = 1.0 / lobe;
    var sum = vec4f();
    for (var i = 0; i < 12; i++) {
        let by = vec2f(around[i]) - inside;
        let turned = vec2f(dot(by, direction), dot(by, vec2f(-direction.y, direction.x))) * scale;
        let distance = min(dot(turned, turned), end);
        var base = 0.4 * distance - 1.0;
        var window = lobe * distance - 1.0;
        base = 1.5625 * base * base - 0.5625;
        window *= window;
        sum += vec4f(colors[i], 1.0) * base * window;
    }
    let least = min(min(colors[3], colors[4]), min(colors[7], colors[8]));
    let most = max(max(colors[3], colors[4]), max(colors[7], colors[8]));
    return colored(clamp(sum.rgb / sum.w, least, most));
}

// Sharpens as much as every pixel can take without leaving the range of those around it. How much of that is wanted is
// in the place of the shown part.
@fragment
fn sharpen(in: Vertex) -> @location(0) vec4f {
    let at = vec2i(in.uv * vec2f(textureDimensions(picture)));
    let above = at_pixel(at + vec2i(0, -1));
    let left = at_pixel(at + vec2i(-1, 0));
    let here = at_pixel(at);
    let right = at_pixel(at + vec2i(1, 0));
    let below = at_pixel(at + vec2i(0, 1));
    let least = min(min(above, left), min(right, below));
    let most = max(max(above, left), max(right, below));
    let down = least / max(4.0 * most, vec3f(1e-5));
    let up = (1.0 - most) / min(4.0 * least - 4.0, vec3f(-1e-5));
    let lobes = max(-down, up);
    let limit = 0.25 - 1.0 / 16.0;
    let lobe = max(-limit, min(max(lobes.r, max(lobes.g, lobes.b)), 0.0)) * part.x;
    return vec4f((lobe * (above + left + right + below) + here) / (4.0 * lobe + 1.0), 1.0);
}
