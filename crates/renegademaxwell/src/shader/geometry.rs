// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/geometry.rs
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

//! Geometry programs, which make new primitives out of those that vertex programs give them.
//!
//! The host has no such stage. Its vertex stage does the work of both instead: for each vertex that may come out, it
//! runs the vertex program for all corners of a primitive, then the geometry program, and keeps the one vertex that it
//! is there for. Vertices that never come out all land in the same place, where nothing shows.

use super::*;
use crate::render::Topology;

/// Which layer of the targets a primitive goes to.
pub(super) const LAYER: u32 = 0x64;
pub(super) const PRIMITIVE_NUMBER: u32 = 0x60;
/// Marks where vertices come out, and where a strip of them ends.
const EMIT: &str = "@emit@";
const CUT: &str = "@cut@";

/// What the header of a geometry program tells.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Geometry {
    /// What comes out, as strips.
    pub topology: Topology,
    /// How many vertices come out at most.
    most: u32,
    /// How often it runs for each primitive.
    invocations: u32,
}

impl Geometry {
    pub(super) fn new(header: &[u32; 20]) -> Option<Geometry> {
        let topology = match header[3] >> 24 & 15 {
            1 => Topology::Points,
            6 => Topology::Lines,
            7 => Topology::Triangles,
            _ => return None,
        };
        const MOST: u32 = 1024;
        let most = (header[4] & 0xfff).min(MOST);
        Some(Geometry { topology, most, invocations: (header[2] >> 24).max(1) })
    }

    /// Vertices of each primitive that comes out.
    fn corners(self) -> u32 {
        corners(self.topology)
    }

    /// How many vertices the host has to draw for each primitive that goes in.
    pub fn vertices(self) -> u32 {
        self.corners() * (self.most + 1).saturating_sub(self.corners()) * self.invocations
    }
}

pub fn corners(topology: Topology) -> u32 {
    match topology {
        Topology::Points => 1,
        Topology::Lines => 2,
        Topology::Triangles => 3,
    }
}

impl Translator<'_> {
    /// An attribute of one of the vertices that go in.
    pub(super) fn read_vertex(&mut self, at: u32, vertex: u32) -> Option<String> {
        if at == PRIMITIVE_NUMBER {
            return Some("primitive".into());
        }
        if !(POSITION..GENERIC_END).contains(&at) {
            return None;
        }
        self.out.reads.insert(at);
        let vertex = self.reg(vertex);
        Some(format!("taken[min({vertex}, corners_in - 1u)].o{at}"))
    }

    pub(super) fn geometry_operation(&mut self, w: u64, top: u32) -> Option<()> {
        let (dst, a) = (bits(w, 0, 8), bits(w, 8, 8));
        match top {
            // Something comes out, a strip ends, or both.
            0xfbe0..=0xfbe7 | 0xebe0..=0xebe7 | 0xf6e0..=0xf6e7 | 0xf7e0..=0xf7e7 => {
                if bit(w, 39) {
                    self.emit(format_args!("{EMIT}"));
                }
                if bit(w, 40) {
                    self.emit(format_args!("{CUT}"));
                }
            }
            // Where a vertex is in the hardware's own memory. Here that is just its number.
            0xefd0..=0xefd7 => {}
            0xf0c8..=0xf0cf => {
                let value = match bits(w, 20, 8) {
                    0x11 => "invocation",
                    0x1d => "(corners_in << 16u)",
                    _ => return None,
                };
                self.set(dst, value);
                return Some(());
            }
            _ => return None,
        }
        let value = self.reg(a);
        self.set(dst, &value);
        Some(())
    }
}

/// What a vertex hands over, from the variables of its outputs. `passed` are the vectors that the next stage wants.
pub(super) fn hand_over(passed: &BTreeSet<u32>, has_layer: bool) -> String {
    let vector = |at: u32| format!("bitcast<vec4f>(vec4u(o{}, o{}, o{}, o{}))", at, at + 4, at + 8, at + 12);
    let mut w = format!("var q: Passed;\nlet p = {};\n", vector(POSITION));
    w += "q.position = vec4f(p.xyz * u.scale.xyz + u.offset.xyz * p.w, p.w);\n";
    if has_layer {
        // Each layer is drawn on its own.
        writeln!(w, "if (o{LAYER} != u.ids.w) {{ q.position = vec4f(2.0, 2.0, 2.0, 1.0); }}").unwrap();
    }
    for i in passed {
        writeln!(w, "q.in{i} = {};", vector(GENERIC + i * 16)).unwrap();
    }
    w
}

/// The variables for the outputs of a stage: those that it writes, and those that the next stage reads.
pub(super) fn outputs(w: &mut String, shader: &Shader, wanted: impl Iterator<Item = u32>) -> BTreeSet<u32> {
    let outputs: BTreeSet<u32> = shader.writes.iter().copied().chain(wanted).chain((0..4).map(|c| POSITION + c * 4)).collect();
    for o in &outputs {
        // What a program does not write is 0, 0, 0, 1.
        writeln!(w, "var o{o} = {};", if o % 16 == 12 { "0x3f800000u" } else { "0u" }).unwrap();
    }
    outputs
}

/// The vertex stage for a program with a geometry stage, whose primitives have `corners_in` corners. At `binding` there
/// is a buffer of words: how many corners there are, the vertex of each corner, and the attributes of all vertices.
pub(super) fn stage(vertex: &Shader, geometry: &Shader, passed: &BTreeSet<u32>, corners_in: u32, binding: usize) -> String {
    let mut w = String::new();
    let Some(description) = geometry.geometry else { return w };
    let corners = description.corners();
    writeln!(w, "@group(0) @binding({binding}) var<storage, read> pulled: array<u32>;").unwrap();
    writeln!(w, "const corners_in = {corners_in}u;").unwrap();

    // The vertex program.
    let mut body = String::new();
    vertex.locals(&mut body);
    let names = outputs(&mut body, vertex, geometry.reads.iter().copied());
    let fields: Vec<String> = names.iter().map(|o| format!("o{o}: u32")).collect();
    let values: Vec<String> = names.iter().map(|o| format!("o{o}")).collect();
    writeln!(w, "struct Taken {{ {} }}", fields.join(", ")).unwrap();
    writeln!(w, "var<private> taken: array<Taken, corners_in>;").unwrap();
    let attributes = attributes(vertex);
    let inputs: String = attributes.iter().map(|i| format!(", in{i}: vec4u")).collect();
    writeln!(w, "fn run_vertex(index: u32, instance: u32{inputs}) -> Taken {{\nvkeep();").unwrap();
    w += &body;
    w += &vertex.body.replace(EXIT, &format!("return Taken({});", values.join(", ")));
    w += "}\n";

    // The geometry program. `wanted` is the first vertex of the primitive that is wanted.
    w += "var<private> wanted: u32; var<private> emitted: u32; var<private> strip: u32; var<private> strip_start: u32;\n";
    w += "var<private> is_odd: bool; var<private> strips: array<u32, 3>; var<private> kept: array<Passed, 3>;\n";
    w += "fn run_geometry(primitive: u32, invocation: u32) {\ngkeep();\n";
    geometry.locals(&mut w);
    outputs(&mut w, geometry, passed.iter().flat_map(|i| (0..4).map(move |c| GENERIC + i * 16 + c * 4)));
    let mut emit = format!("{{ let n = emitted - wanted; if (n < {corners}u) {{\n");
    emit += &hand_over(passed, geometry.writes.contains(&LAYER));
    emit += "kept[n] = q; strips[n] = strip;\nif (n == 0u) { is_odd = ((emitted - strip_start) & 1u) != 0u; } }\n";
    emit += "emitted += 1u; }";
    let own = sprites::fill(&geometry.body, &names, passed);
    let body = own.replace(EMIT, &emit).replace(CUT, "strip += 1u; strip_start = emitted;");
    w += &body.replace(EXIT, "return;");
    w += "}\n";

    let each = (description.vertices() / description.invocations).max(1);
    let words = attributes.len() * 4;
    writeln!(w, "@vertex fn vertex(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> Passed {{").unwrap();
    writeln!(w, "let primitive = index / {}u;", each * description.invocations).unwrap();
    writeln!(w, "wanted = index % {each}u / {corners}u; var corner = index % {corners}u;").unwrap();
    writeln!(w, "for (var i = 0u; i < corners_in; i += 1u) {{ let number = pulled[1u + primitive * corners_in + i];").unwrap();
    writeln!(w, "let at = 1u + pulled[0] + number * {words}u;").unwrap();
    let vector = |i: usize| (0..4).map(|c| format!("pulled[at + {}u]", i * 4 + c)).collect::<Vec<_>>().join(", ");
    let values: String = (0..attributes.len()).map(|i| format!(", vec4u({})", vector(i))).collect();
    writeln!(w, "taken[i] = run_vertex(number, instance{values}); }}").unwrap();
    writeln!(w, "run_geometry(primitive, index / {each}u % {}u);", description.invocations).unwrap();
    // Every second triangle of a strip is the other way around.
    if corners == 3 {
        w += "if (is_odd && corner < 2u) { corner = 1u - corner; }\n";
    }
    writeln!(w, "if (emitted < wanted + {corners}u || strips[0] != strips[{}]) {{", corners - 1).unwrap();
    w += "var nothing: Passed; nothing.position = vec4f(2.0, 2.0, 2.0, 1.0); return nothing; }\nreturn kept[corner];\n}\n";
    w
}

/// The attributes that a vertex program reads.
pub fn attributes(vertex: &Shader) -> Vec<u32> {
    vectors(&vertex.reads).into_iter().collect()
}

impl Shader {
    /// Whether it chooses the layer to draw on.
    pub fn writes_layer(&self) -> bool {
        self.writes.contains(&LAYER)
    }
}
