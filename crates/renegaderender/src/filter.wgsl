// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/filter.wgsl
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

// Other ways to make a picture as large as the window. This goes after present.wgsl, whose names it uses.

fn at_pixel(place: vec2i) -> vec3f {
    return textureLoad(picture, clamp(place, vec2i(), vec2i(textureDimensions(picture)) - 1), 0).rgb;
}

// Every pixel stays a square.
@fragment
fn pixels(in: Vertex) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(picture));
    let at = (part.xy + in.uv * part.zw) * size;
    let step = max(abs(vec2f(dpdx(at.x), dpdy(at.y))), vec2f(1e-4));
    // Only where two of them meet inside of one on the screen are they mixed, so that all look equally large.
    let near = round(at);
    let place = near + clamp((at - near) / step, vec2f(-0.5), vec2f(0.5));
    return colored(textureSampleLevel(picture, smooth_sampler, place / size, 0.0).rgb);
}

fn brightness(color: vec3f) -> f32 { return dot(color, vec3f(0.299, 0.587, 0.114)); }

// A cubic curve that keeps edges sharp.
fn weight(squared: f32) -> f32 {
    let r = min(sqrt(squared), 2.0);
    if (r < 1.0) { return (1.5 * r - 2.5) * r * r + 1.0; }
    return ((-0.5 * r + 2.5) * r - 4.0) * r + 2.0;
}

// Looks along edges and not across them, so that they get neither steps nor blur.
@fragment
fn sharp(in: Vertex) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(picture));
    let at = (part.xy + in.uv * part.zw) * size;
    let step = abs(vec2f(dpdx(at.x), dpdy(at.y)));
    if (all(abs(step - 1.0) < vec2f(0.001))) {
        return colored(textureSampleLevel(picture, smooth_sampler, at / size, 0.0).rgb);
    }
    if (max(step.x, step.y) > 1.001) {
        // It gets smaller, and nothing may be left out.
        var sum = vec3f();
        for (var i = 0; i < 4; i++) {
            let by = (vec2f(f32(i % 2), f32(i / 2)) - 0.5) * 0.5 * step;
            sum += textureSampleLevel(picture, smooth_sampler, (at + by) / size, 0.0).rgb;
        }
        return colored(sum / 4.0);
    }
    let first = floor(at - 0.5);
    let inside = at - 0.5 - first;
    var colors: array<vec3f, 16>;
    var bright: array<f32, 16>;
    for (var i = 0; i < 16; i++) {
        colors[i] = at_pixel(vec2i(first) + vec2i(i % 4, i / 4) - 1);
        bright[i] = brightness(colors[i]);
    }
    // Which way it gets brighter around here, and how much all agree on that.
    var slopes = vec3f();
    for (var i = 0; i < 4; i++) {
        let middle = 5 + i % 2 + i / 2 * 4;
        let slope = vec2f(bright[middle + 1] - bright[middle - 1], bright[middle + 4] - bright[middle - 4]);
        let near = abs(1.0 - f32(i % 2) - inside.x) * abs(1.0 - f32(i / 2) - inside.y);
        slopes += vec3f(slope * slope, slope.x * slope.y) * near;
    }
    let apart = vec2f(slopes.x - slopes.y, 2.0 * slopes.z);
    let clear = length(apart) / (slopes.x + slopes.y + 1e-4);
    var across = vec2f(1.0, 0.0);
    if (clear > 0.01) {
        let angle = 0.5 * atan2(apart.y, apart.x);
        across = vec2f(cos(angle), sin(angle));
    }
    // In its own size there is nothing to do.
    let larger = clamp((1.0 - max(step.x, step.y)) * 3.0, 0.0, 1.0);
    let along = mix(1.0, 0.45, clear * clear * larger);
    var sum = vec4f();
    for (var i = 0; i < 16; i++) {
        let by = vec2f(f32(i % 4), f32(i / 4)) - 1.0 - inside;
        let turned = vec2f(dot(by, across), dot(by, vec2f(-across.y, across.x)));
        sum += vec4f(colors[i], 1.0) * weight(dot(turned * turned, vec2f(1.0, along)));
    }
    // Nothing may be brighter or darker than everything next to it.
    let least = min(min(colors[5], colors[6]), min(colors[9], colors[10]));
    let most = max(max(colors[5], colors[6]), max(colors[9], colors[10]));
    return colored(clamp(sum.rgb / sum.w, least, most));
}
