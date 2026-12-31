// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/tessellation.rs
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

//! Programs that make a fine grid out of each patch.
//!
//! The host has no such stages. Its vertex stage does the work of all of them, for one point of the grid each time: it runs
//! the vertex program for the corners of the patch, the control program for those that it makes, and the evaluation program
//! for the point. How fine a patch gets is only known then. So every patch has a grid that is fine enough for all, whose
//! points move to the closest one that the patch really has. Points on the edges only depend on the level of that edge, as
//! patches next to each other have to fit.

use super::*;
use crate::render::Topology;

/// Words of the buffer before the corners: their number, the levels from registers, and the points on a side of a grid.
pub const HEAD: usize = 8;
/// The levels of the edges and of the inside.
const LEVELS: u32 = 0x18;
const PATCH_END: u32 = 0x200;
const COORDINATES_AT: std::ops::Range<u32> = 0x2f0..0x2f8;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Domain {
    Lines,
    Triangles,
    Quads,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Spacing {
    Equal,
    Odd,
    Even,
}

/// What the grid of a patch is like.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Grid {
    pub domain: Domain,
    pub spacing: Spacing,
    pub topology: Topology,
    pub clockwise: bool,
}

impl Grid {
    /// By the register that says it.
    pub fn new(v: u32) -> Option<Grid> {
        let domain = match v & 3 {
            0 => Domain::Lines,
            1 => Domain::Triangles,
            2 => Domain::Quads,
            _ => return None,
        };
        let spacing = match v >> 4 & 3 {
            1 => Spacing::Odd,
            2 => Spacing::Even,
            _ => Spacing::Equal,
        };
        let topology = match (v >> 8 & 3, domain) {
            (0, _) => Topology::Points,
            (_, Domain::Lines) | (1, _) => Topology::Lines,
            _ => Topology::Triangles,
        };
        Some(Grid { domain, spacing, topology, clockwise: v >> 8 & 3 == 2 })
    }

    /// The points of one patch that belong together, by their number in a square grid.
    pub fn indices(self, side: u32) -> Vec<u32> {
        let at = |x: u32, y: u32| y * (side + 1) + x;
        let is_inside = |x: u32, y: u32| self.domain != Domain::Triangles || x + y <= side;
        let mut out = Vec::new();
        for y in 0..=side {
            for x in (0..=side).filter(|&x| is_inside(x, y)) {
                if self.topology == Topology::Points {
                    if self.domain != Domain::Lines || y < side {
                        out.push(at(x, y));
                    }
                    continue;
                }
                if self.domain == Domain::Lines {
                    if x < side && y < side {
                        out.extend([at(x, y), at(x + 1, y)]);
                    }
                    continue;
                }
                let squares = [[(x, y), (x + 1, y), (x, y + 1)], [(x + 1, y), (x + 1, y + 1), (x, y + 1)]];
                for corners in squares.into_iter().filter(|t| t.iter().all(|&(x, y)| x <= side && y <= side && is_inside(x, y))) {
                    let [a, b, c] = corners.map(|(x, y)| at(x, y));
                    match (self.topology, self.clockwise) {
                        (Topology::Lines, _) => out.extend([a, b, b, c, c, a]),
                        (_, true) => out.extend([a, c, b]),
                        (_, false) => out.extend([a, b, c]),
                    }
                }
            }
        }
        out
    }

    /// Numbers for points of one patch.
    pub fn points(side: u32) -> u32 {
        (side + 1) * (side + 1)
    }
}

/// The stages between vertices and pixels of such a program.
#[derive(Clone, Copy)]
pub struct Tessellation<'a> {
    pub control: Option<&'a Shader>,
    pub evaluation: &'a Shader,
    pub grid: Grid,
    /// Corners of each patch that goes in.
    pub corners: u32,
}

impl Shader {
    /// How many corners a control program makes.
    fn made(&self) -> u32 {
        const MOST: u32 = 32;
        self.threads.clamp(1, MOST)
    }
}

impl Translator<'_> {
    /// Reads something in the control and evaluation stages. `w` is the whole instruction.
    pub(super) fn read_patch(&mut self, at: u32, w: u64) -> Option<String> {
        let (is_patch, is_output) = (bit(w, 31), bit(w, 32));
        if is_patch {
            return (at < PATCH_END).then(|| {
                self.out.patch.insert(at);
                format!("h{at}")
            });
        }
        if self.stage == Stage::Evaluation && COORDINATES_AT.contains(&at) {
            return Some(format!("bitcast<u32>(coordinate[{}])", (at - COORDINATES_AT.start) / 4));
        }
        let vertex = bits(w, 39, 8);
        if self.stage == Stage::Control && !is_output {
            return self.read_vertex(at, vertex);
        }
        if at == geometry::PRIMITIVE_NUMBER {
            return Some("primitive".into());
        }
        if !(POSITION..GENERIC_END).contains(&at) {
            return None;
        }
        if self.stage == Stage::Control {
            self.out.writes.insert(at);
            self.out.reads_made = true;
        } else {
            self.out.reads.insert(at);
        }
        let vertex = self.reg(vertex);
        Some(format!("made[min({vertex}, corners_made - 1u)].o{at}"))
    }

    /// The variable for something that a control program writes, about the patch or about its corner.
    pub(super) fn patch_output(&mut self, at: u32, w: u64) -> Option<String> {
        if !bit(w, 31) {
            return Some(self.output(at));
        }
        (at < PATCH_END).then(|| {
            self.out.patch.insert(at);
            format!("h{at}")
        })
    }
}

const GRID: &str = "
fn level_of(level: u32, side: u32) -> u32 {
    let most = f32(side);
    let level_now = ceil(clamp(bitcast<f32>(level), 1.0, most));
    if (spacing == 1u) { return min(2u * (u32(level_now) / 2u) + 1u, max(side - 1u, 1u) | 1u); }
    if (spacing == 2u) { return min(2u * ((u32(level_now) + 1u) / 2u), max(side & 0xfffffffeu, 1u)); }
    return u32(level_now);
}
// Counted in steps of a level.
fn steps_of(place: u32, side: u32, level: u32) -> u32 { return place * level / side; }
fn part_of(place: u32, side: u32, level: u32) -> f32 { return f32(steps_of(place, side, level)) / f32(level); }
fn place_in_patch(x: u32, y: u32, side: u32) -> vec3f {
    let edge = vec4u(level_of(h0, side), level_of(h4, side), level_of(h8, side), level_of(h12, side));
    var inside = vec2u(level_of(h16, side), level_of(h20, side));
    // An inside without points of its own gets one as soon as the edges have some.
    let least = select(1u, min(2u, side), max(max(edge.x, edge.y), max(edge.z, edge.w)) > 1u);
    inside = max(inside, vec2u(least));
";
const LINES: &str = "return vec3f(part_of(x, side, edge.y), part_of(y, side, edge.x), 0.0);\n}\n";
const TRIANGLES: &str = "
    if (x == 0u) { let v = part_of(y, side, edge.x); return vec3f(0.0, v, 1.0 - v); }
    if (y == 0u) { let v = part_of(x, side, edge.y); return vec3f(v, 0.0, 1.0 - v); }
    if (x + y >= side) { let v = part_of(x, side, edge.z); return vec3f(v, 1.0 - v, 0.0); }
    let a = steps_of(x, side, inside.x);
    let b = steps_of(y, side, inside.x);
    return vec3f(f32(a), f32(b), f32(inside.x - a - b)) / f32(inside.x);
}
";
const QUADS: &str = "
    if (x == 0u) { return vec3f(0.0, part_of(y, side, edge.x), 0.0); }
    if (x == side) { return vec3f(1.0, part_of(y, side, edge.z), 0.0); }
    if (y == 0u) { return vec3f(part_of(x, side, edge.y), 0.0, 0.0); }
    if (y == side) { return vec3f(part_of(x, side, edge.w), 1.0, 0.0); }
    return vec3f(part_of(x, side, inside.x), part_of(y, side, inside.y), 0.0);
}
";

/// The variables for the outputs of a program, and a structure of that name with all of them.
fn structure(name: &str, outputs: &BTreeSet<u32>) -> (String, String) {
    let fields: Vec<String> = outputs.iter().map(|o| format!("o{o}: u32")).collect();
    let values: Vec<String> = outputs.iter().map(|o| format!("o{o}")).collect();
    (format!("struct {name} {{ {} }}\n", fields.join(", ")), format!("return {name}({});", values.join(", ")))
}

/// The vertex stage for a program with a grid. At `binding` there is a buffer like that for geometry programs, with a longer
/// head.
pub(super) fn stage(vertex: &Shader, t: &Tessellation, passed: &BTreeSet<u32>, binding: usize) -> String {
    let mut w = String::new();
    let corners = t.corners;
    let made = t.control.map_or(corners, Shader::made);
    writeln!(w, "@group(0) @binding({binding}) var<storage, read> pulled: array<u32>;").unwrap();
    writeln!(w, "const corners_in = {corners}u; const corners_made = {made}u; const spacing = {}u;", t.grid.spacing as u32).unwrap();
    let patch = [t.control, Some(t.evaluation)].into_iter().flatten().flat_map(|s| s.patch.iter().copied());
    let patch: BTreeSet<u32> = patch.chain((0..LEVELS).step_by(4)).collect();
    patch.iter().for_each(|at| writeln!(w, "var<private> h{at}: u32;").unwrap());

    // The vertex program.
    let mut body = String::new();
    vertex.locals(&mut body);
    let names = geometry::outputs(&mut body, vertex, t.control.unwrap_or(t.evaluation).reads.iter().copied());
    let (taken, hand_over) = structure("Taken", &names);
    w += &taken;
    writeln!(w, "var<private> taken: array<Taken, corners_in>;").unwrap();
    let attributes = attributes(vertex);
    let inputs: String = attributes.iter().map(|i| format!(", in{i}: vec4u")).collect();
    writeln!(w, "fn run_vertex(index: u32, instance: u32{inputs}) -> Taken {{\nvkeep();").unwrap();
    w += &body;
    w += &vertex.body.replace(EXIT, &hand_over);
    w += "}\n";

    // The control program.
    let mut control = String::new();
    if let Some(shader) = t.control {
        let mut body = String::new();
        shader.locals(&mut body);
        let names = geometry::outputs(&mut body, shader, t.evaluation.reads.iter().copied());
        let (structure, hand_over) = structure("Made", &names);
        w += &structure;
        writeln!(w, "var<private> made: array<Made, corners_made>;").unwrap();
        writeln!(w, "fn run_control(primitive: u32, invocation: u32) -> Made {{\nhkeep();").unwrap();
        w += &body;
        w += &shader.body.replace(EXIT, &hand_over);
        w += "}\n";
        // All of them run side by side. What one reads of another is there the second time.
        let rounds = if shader.reads_made { 2 } else { 1 };
        writeln!(control, "for (var round = 0u; round < {rounds}u; round += 1u) {{").unwrap();
        control += "for (var i = 0u; i < corners_made; i += 1u) { made[i] = run_control(primitive, i); } }\n";
    } else {
        w += "var<private> made: array<Taken, corners_made>;\n";
        control += "for (var i = 0u; i < corners_made; i += 1u) { made[i] = taken[i]; }\n";
        (0..LEVELS / 4).for_each(|i| writeln!(control, "h{} = pulled[{}];", i * 4, i + 1).unwrap());
    }

    // The evaluation program.
    writeln!(w, "fn run_evaluation(primitive: u32, coordinate: vec3f) -> Passed {{\nekeep();").unwrap();
    t.evaluation.locals(&mut w);
    geometry::outputs(&mut w, t.evaluation, passed.iter().flat_map(|i| (0..4).map(move |c| GENERIC + i * 16 + c * 4)));
    let exit = format!("{{ {}return q; }}", geometry::hand_over(passed, t.evaluation.writes_layer()));
    w += &t.evaluation.body.replace(EXIT, &exit);
    w += "}\n";
    w += GRID;
    w += match t.grid.domain {
        Domain::Lines => LINES,
        Domain::Triangles => TRIANGLES,
        Domain::Quads => QUADS,
    };

    let words = attributes.len() * 4;
    writeln!(w, "@vertex fn vertex(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> Passed {{").unwrap();
    w += "let side = pulled[7]; let points = (side + 1u) * (side + 1u);\n";
    w += "let primitive = index / points; let point = index % points;\n";
    writeln!(w, "for (var i = 0u; i < corners_in; i += 1u) {{ let number = pulled[{HEAD}u + primitive * corners_in + i];").unwrap();
    writeln!(w, "let at = {HEAD}u + pulled[0] + number * {words}u;").unwrap();
    let vector = |i: usize| (0..4).map(|c| format!("pulled[at + {}u]", i * 4 + c)).collect::<Vec<_>>().join(", ");
    let values: String = (0..attributes.len()).map(|i| format!(", vec4u({})", vector(i))).collect();
    writeln!(w, "taken[i] = run_vertex(number, instance{values}); }}").unwrap();
    w += &control;
    // A patch with an edge that has no parts is left out.
    let edges = match t.grid.domain {
        Domain::Lines => 2,
        Domain::Triangles => 3,
        Domain::Quads => 4,
    };
    let is_there: Vec<String> = (0..edges).map(|i| format!("bitcast<f32>(h{}) > 0.0", i * 4)).collect();
    writeln!(w, "if (!({})) {{", is_there.join(" && ")).unwrap();
    w += "var nothing: Passed; nothing.position = vec4f(2.0, 2.0, 2.0, 1.0); return nothing; }\n";
    w += "return run_evaluation(primitive, place_in_patch(point % (side + 1u), point / (side + 1u), side));\n}\n";
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_cover_a_patch() {
        // 2: quads, 1: triangles. 3 << 8: counterclockwise.
        let area = |v: u32| {
            let points = Grid::new(v).unwrap().indices(4);
            let place = |i: u32| ((i % 5) as f32 / 4.0, (i / 5) as f32 / 4.0);
            let one = |t: &[u32]| {
                let [(ax, ay), (bx, by), (cx, cy)] = [t[0], t[1], t[2]].map(place);
                ((bx - ax) * (cy - ay) - (cx - ax) * (by - ay)) / 2.0
            };
            points.chunks_exact(3).map(one).sum::<f32>()
        };
        assert_eq!((area(2 | 3 << 8), area(1 | 3 << 8), area(2 | 2 << 8)), (1.0, 0.5, -1.0));
        assert_eq!(Grid::new(1).unwrap().indices(4).len(), 15);
        assert_eq!(Grid::new(1 << 8).unwrap().indices(4).len(), 4 * 4 * 2);
    }
}
