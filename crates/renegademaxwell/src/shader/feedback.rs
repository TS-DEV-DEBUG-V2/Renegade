// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/feedback.rs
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

//! Vertex programs whose outputs go to memory ("transform feedback"). Games move the points of their characters this
//! way, once for all the times that they draw them.
//!
//! WebGPU has no such thing, so a compute program runs the vertex program for each point.

use super::*;

/// What one buffer gets of each point.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Recorded {
    /// Words from one point to the next.
    pub stride: u32,
    /// The words of the outputs that are written one after the other, counted from the start of all outputs.
    pub words: Vec<u8>,
}

/// How many points one group of the program does.
pub const GROUP: u32 = 64;
/// How many words are before the list of points: its length, and where each buffer goes on.
pub const HEADER: usize = 1 + 4;

/// The program for up to 4 buffers. Its last bindings are a buffer with the header, the list of points and the attributes
/// of all vertices, and then the buffers that are written.
pub fn link_feedback(vertex: &Shader, purpose: &Purpose, buffers: &[Recorded]) -> Program {
    let declared = declare(&[(Stage::Vertex, vertex, 'v')], purpose);
    let (mut w, mut bindings, next) = (declared.wgsl, declared.bindings, declared.next);
    writeln!(w, "@group(0) @binding({next}) var<storage, read> pulled: array<u32>;").unwrap();
    bindings.push(Binding::Storage { writes: false });
    for i in 0..buffers.len() {
        writeln!(w, "@group(0) @binding({}) var<storage, read_write> recorded{i}: array<u32>;", next + 1 + i).unwrap();
        bindings.push(Binding::Storage { writes: true });
    }

    let attributes = points::others(attributes(vertex), &purpose.points);
    let inputs: String = attributes.iter().map(|i| format!(", in{i}: vec4u")).collect();
    writeln!(w, "fn run_vertex(point: u32, index: u32, instance: u32{inputs}) {{\nvkeep();").unwrap();
    w += &points::read(&purpose.points);
    vertex.locals(&mut w);
    let wanted = buffers.iter().flat_map(|b| &b.words).map(|&word| word as u32 * 4);
    geometry::outputs(&mut w, vertex, wanted);
    let mut exit = String::from("{\n");
    for (i, buffer) in buffers.iter().enumerate() {
        let stride = buffer.stride;
        writeln!(exit, "{{ let at = pulled[{}] + point * {stride}u;", 1 + i).unwrap();
        writeln!(exit, "if (at + {stride}u <= arrayLength(&recorded{i})) {{").unwrap();
        for (k, &word) in buffer.words.iter().enumerate().take(stride as usize) {
            writeln!(exit, "recorded{i}[at + {k}u] = o{};", word as u32 * 4).unwrap();
        }
        exit += "} }\n";
    }
    exit += "return; }";
    w += &vertex.body.replace(EXIT, &exit);
    w += "}\n";

    writeln!(w, "@compute @workgroup_size({GROUP}) fn compute(@builtin(global_invocation_id) id: vec3u) {{").unwrap();
    writeln!(w, "if (id.x >= pulled[0]) {{ return; }}\nlet number = pulled[{HEADER}u + id.x];").unwrap();
    writeln!(w, "let at = {HEADER}u + pulled[0] + number * {}u;", attributes.len() * 4).unwrap();
    let vector = |i: usize| (0..4).map(|c| format!("pulled[at + {}u]", i * 4 + c)).collect::<Vec<_>>().join(", ");
    let values: String = (0..attributes.len()).map(|i| format!(", vec4u({})", vector(i))).collect();
    writeln!(w, "run_vertex(id.x, number, 0u{values});\n}}").unwrap();
    Program { wgsl: w, bindings, attributes: Vec::new(), colors: 0, origin: None }
}
