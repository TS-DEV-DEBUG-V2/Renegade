// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/rife/many.rs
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

//! The shaders for the steps of the network. Each makes some pixels at once that lie next to each other. They share their
//! weights and most of what they look at, so there is only a small part of the reading from memory. All loops over places are
//! written out, which GPUs like better than any array.

use std::fmt::Write;

use super::model::Layer;

const START: &str = "
struct Sizes {
    given: vec2u,
    made: vec2u,
}

@group(0) @binding(0) var<uniform> sizes: Sizes;
@group(0) @binding(1) var<storage, read> given: array<vec4f>;
@group(0) @binding(2) var<storage, read_write> made: array<vec4f>;
@group(0) @binding(3) var<storage, read> weights: array<mat4x4f>;
@group(0) @binding(4) var<storage, read> bias: array<vec4f>;
";

/// What every shader starts with: `FROM` and `TO` groups of four channels, and a function that puts a pixel in its place.
fn start(layer: Layer) -> String {
    let (from, to) = (layer.from.div_ceil(4), layer.to.div_ceil(4));
    let sum = if layer.adds { "sum + given[place]" } else { "sum" };
    let result = if layer.grows { "all" } else { "select(all * 0.2, all, all > vec4f(0.0))" };
    format!(
        "const FROM = {from}u;\nconst TO = {to}u;\n{START}
fn finish(sum: vec4f, x: u32, y: u32, z: u32) {{
    if x < sizes.made.x && y < sizes.made.y {{
        let place = (y * sizes.made.x + x) * TO + z;
        let all = {sum};
        made[place] = {result};
    }}
}}
"
    )
}

/// Columns and rows of pixels that are made at once.
fn block(layer: Layer) -> (u32, u32) {
    // With a stride there is more to look at for each of them, and it all has to fit.
    (4, if layer.stride == 1 { 2 } else { 1 })
}

/// Writes lines that say where these pixels of what is given are. Outside of the picture everything is zero.
fn places(add: &mut impl FnMut(String), columns: u32, rows: u32) {
    for (name, count) in [("x", columns), ("y", rows)] {
        for i in 0..count {
            add(format!("let {name}{i} = corner.{name} + {i}u;"));
            add(format!("let is_{name}{i} = {name}{i} < sizes.given.{name};"));
        }
    }
    for y in 0..rows {
        for x in 0..columns {
            add(format!("let at{y}_{x} = select(0u, (y{y} * sizes.given.x + x{x}) * FROM, is_x{x} && is_y{y});"));
            add(format!("let on{y}_{x} = select(0.0, 1.0, is_x{x} && is_y{y});"));
        }
    }
}

fn values(add: &mut impl FnMut(String), columns: u32, rows: u32) {
    for y in 0..rows {
        for x in 0..columns {
            add(format!("let v{y}_{x} = given[at{y}_{x} + i] * on{y}_{x};"));
        }
    }
}

/// Each pixel gets a sum of the nine around it.
fn around(layer: Layer) -> String {
    let (columns, rows) = block(layer);
    let stride = layer.stride;
    let mut code = start(layer);
    let mut add = |line: String| writeln!(code, "{line}").unwrap();
    // All channels of a place come one after the other, so that what they look at is still in the GPU's cache.
    add("@compute @workgroup_size(8, 4, 2)\nfn main(@builtin(global_invocation_id) id: vec3u) {".into());
    add(format!("let first = id.yz * vec2u({columns}u, {rows}u);"));
    add("if any(first >= sizes.made) || id.x >= TO { return; }".into());
    add(format!("let corner = first * {stride}u - 1u;"));
    let (wide, high) = ((columns - 1) * stride + 3, (rows - 1) * stride + 3);
    places(&mut add, wide, high);
    let pixels = || (0..rows).flat_map(|y| (0..columns).map(move |x| (y, x)));
    pixels().for_each(|(y, x)| add(format!("var sum{y}_{x} = bias[id.x];")));
    add("for (var i = 0u; i < FROM; i++) {".into());
    values(&mut add, wide, high);
    for place in 0..9 {
        add(format!("{{ let w = weights[(id.x * 9u + {place}u) * FROM + i];"));
        for (y, x) in pixels() {
            add(format!("sum{y}_{x} += w * v{}_{};", y * stride + place / 3, x * stride + place % 3));
        }
        add("}".into());
    }
    add("}".into());
    pixels().for_each(|(y, x)| add(format!("finish(sum{y}_{x}, first.x + {x}u, first.y + {y}u, id.x);")));
    add("}".into());
    code
}

/// So many places of what is given are looked at together when a picture grows.
const WIDE: u32 = 4;

/// Makes a picture of twice the size: each given pixel adds something to 16 around it. The four that are made at a corner of
/// given pixels look at the same four of these.
fn grown(layer: Layer) -> String {
    let mut code = start(layer);
    let mut add = |line: String| writeln!(code, "{line}").unwrap();
    add("@compute @workgroup_size(8, 8)\nfn main(@builtin(global_invocation_id) id: vec3u) {".into());
    add(format!("let first = id.xy * vec2u({WIDE}u, 1u);"));
    add("if any(first > sizes.given) { return; }".into());
    add("let corner = first - 1u;".into());
    places(&mut add, WIDE + 1, 2);
    let pixels = || (0..2).flat_map(|y| (0..WIDE * 2).map(move |x| (y, x)));
    pixels().for_each(|(y, x)| add(format!("var sum{y}_{x} = bias[id.z];")));
    add("for (var i = 0u; i < FROM; i++) {".into());
    values(&mut add, WIDE + 1, 2);
    for place in 0..16 {
        let (y, x) = (place / 4, place % 4);
        add(format!("{{ let w = weights[(id.z * 16u + {place}u) * FROM + i];"));
        for at in 0..WIDE {
            // The first half of the kernel belongs to the later one of two given pixels.
            add(format!("sum{}_{} += w * v{}_{};", y % 2, at * 2 + x % 2, 1 - y / 2, at + 1 - x / 2));
        }
        add("}".into());
    }
    add("}".into());
    pixels().for_each(|(y, x)| add(format!("finish(sum{y}_{x}, first.x * 2u + {x}u - 1u, first.y * 2u + {y}u - 1u, id.z);")));
    add("}".into());
    code
}

pub fn shader(layer: Layer) -> String {
    if layer.grows { grown(layer) } else { around(layer) }
}

/// How many times the shader has to run for a picture of the size that goes in.
pub fn count(layer: Layer, size: [u32; 2]) -> [u32; 3] {
    let groups = layer.to.div_ceil(4);
    if layer.grows {
        return [(size[0] + 1).div_ceil(WIDE * 8), (size[1] + 1).div_ceil(8), groups];
    }
    let (columns, rows) = block(layer);
    let [width, height] = size.map(|v| v / layer.stride);
    [groups.div_ceil(8), width.div_ceil(columns * 4), height.div_ceil(rows * 2)]
}
