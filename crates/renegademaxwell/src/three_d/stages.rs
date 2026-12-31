// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/stages.rs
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

//! Vertex programs of two parts, and what draws with a tessellation program need, see `shader::tessellation`.

use super::*;
use crate::shader::{Grid, HEAD};

/// The type of draws whose primitives have as many corners as a register says.
const PATCHES: u32 = 14;
/// Points on a side of the grid if only the GPU knows how many are needed, and at most.
const USUAL_SIDE: u32 = 16;
const MOST_SIDE: u32 = 64;
/// How many triangles, lines or points a draw can have in all of its grids.
const MOST_INDICES: usize = 1 << 24;

/// A vertex program of two parts, with the code of both.
pub(super) struct Double {
    first: Code,
    second: Code,
    shader: Option<(usize, Rc<Shader>)>,
}

/// The stages between vertices and pixels.
pub(super) enum Middle {
    None,
    Geometry((usize, Rc<Shader>)),
    Tessellation { control: Option<(usize, Rc<Shader>)>, evaluation: (usize, Rc<Shader>), grid: Grid },
}

impl Middle {
    pub fn stages(&self) -> Vec<(Stage, &Shader)> {
        match self {
            Middle::None => Vec::new(),
            Middle::Geometry(g) => vec![(Stage::Geometry, &*g.1)],
            Middle::Tessellation { control, evaluation, .. } => {
                let control = control.iter().map(|c| (Stage::Control, &*c.1));
                control.chain([(Stage::Evaluation, &*evaluation.1)]).collect()
            }
        }
    }

    /// What tells programs with other stages apart, and the grid.
    pub fn numbers(&self) -> ([usize; 2], Option<Grid>) {
        match self {
            Middle::None => ([0, 0], None),
            Middle::Geometry(g) => ([g.0, 0], None),
            Middle::Tessellation { control, evaluation, grid } => ([control.as_ref().map_or(0, |c| c.0), evaluation.0], Some(*grid)),
        }
    }

    pub fn for_link(&self, corners: u32) -> shader::Between<'_> {
        match self {
            Middle::None => shader::Between::Nothing,
            Middle::Geometry(g) => shader::Between::Geometry(&g.1, corners),
            Middle::Tessellation { control, evaluation, grid } => shader::Between::Tessellation(shader::Tessellation {
                control: control.as_ref().map(|c| &*c.1),
                evaluation: &evaluation.1,
                grid: *grid,
                corners,
            }),
        }
    }

    /// The number of each shader.
    pub fn shaders(&self) -> Vec<(Stage, usize)> {
        match self {
            Middle::None => Vec::new(),
            Middle::Geometry(g) => vec![(Stage::Geometry, g.0)],
            Middle::Tessellation { control, evaluation, .. } => {
                control.iter().map(|c| (Stage::Control, c.0)).chain([(Stage::Evaluation, evaluation.0)]).collect()
            }
        }
    }

    pub fn is_none(&self) -> bool {
        matches!(self, Middle::None)
    }
}

/// The corners of patches.
pub(super) fn patches(r: &Registers, vertices: &[u32], restart: Option<u32>) -> Result<(u32, Vec<u32>), String> {
    const MOST_CORNERS: u32 = 32;
    let corners = r[0x373] & 0xff;
    if r[0x586] & 0xffff != PATCHES || !(1..=MOST_CORNERS).contains(&corners) {
        return Err(format!("patches of {corners} corners, as primitives of kind {}", r[0x586] & 0xffff));
    }
    let n = corners as usize;
    let whole = vertices.split(|&v| Some(v) == restart).flat_map(|v| &v[..v.len() / n * n]);
    Ok((corners, whole.copied().collect()))
}

/// How fine the grid of each patch has to be, and the buffer with the corners and attributes.
fn side(r: &Registers, has_control: bool, patches: usize, each: impl Fn(u32) -> usize) -> u32 {
    let mut side = if has_control {
        USUAL_SIDE
    } else {
        let most = (0..6).map(|i| float(r, 0xc9 + i)).filter(|l| l.is_finite()).fold(1.0, f32::max);
        (most.ceil() as u32 + 1).clamp(2, MOST_SIDE)
    };
    while side > 1 && patches.saturating_mul(each(side)) > MOST_INDICES {
        side /= 2;
    }
    side
}

/// The buffer for the vertex stage and the points to draw, for patches with these corners.
pub(super) fn grids(
    r: &Registers,
    grid: Grid,
    has_control: bool,
    corners: u32,
    indices: &[u32],
    vertices: &[u8],
    instance: u32,
) -> (Storage, Vec<u32>) {
    let patches = indices.len() as u32 / corners;
    let side = side(r, has_control, patches as usize, |side| (side * side * 6) as usize);
    let mut head = [0; HEAD];
    head[0] = indices.len() as u32;
    head[1..7].copy_from_slice(&r[0xc9..0xcf]);
    head[7] = side;
    let mut data: Vec<u8> = head.iter().chain(indices).flat_map(|v| v.to_le_bytes()).collect();
    data.extend_from_slice(vertices);
    let one = grid.indices(side);
    let points = Grid::points(side);
    let all = (0..patches).flat_map(|p| one.iter().map(move |i| p * points + i)).collect();
    (geometry::named(data, instance), all)
}

impl ThreeD {
    pub(super) fn middle(&mut self, r: &Registers, host: &mut dyn Host) -> Result<Middle, String> {
        let [control, evaluation, geometry] = [0x820, 0x830, 0x840].map(|at| r[at] & 1 != 0);
        Ok(match (evaluation, geometry) {
            (true, true) => return Err("a program with both tessellation and geometry".into()),
            (true, false) => Middle::Tessellation {
                control: if control { Some(self.shader(r, host, Stage::Control, 0x820)?) } else { None },
                evaluation: self.shader(r, host, Stage::Evaluation, 0x830)?,
                grid: Grid::new(r[0xc8]).ok_or("an unknown kind of tessellation")?,
            },
            (false, true) => Middle::Geometry(self.shader(r, host, Stage::Geometry, 0x840)?),
            (false, false) => Middle::None,
        })
    }

    /// The vertex program, which may have a part before it.
    pub(super) fn vertex_shader(&mut self, r: &Registers, host: &mut dyn Host) -> Result<(usize, Rc<Shader>), String> {
        if r[0x800] & 1 == 0 {
            return self.shader(r, host, Stage::Vertex, 0x810);
        }
        const UNTRANSLATED: &str = "a double vertex shader that could not be translated";
        let base = address(r, 0x582);
        let places = [base.wrapping_add(r[0x801] as u64), base.wrapping_add(r[0x811] as u64)];
        if let Some(known) = self.doubles.get_mut(&places) {
            if known.first.is_same(host, places[0]) && known.second.is_same(host, places[1]) {
                return known.shader.clone().ok_or_else(|| UNTRANSLATED.into());
            }
        }
        let [mut first, mut second] = places.map(|at| code_at(host, at));
        let shader = match shader::translate_pair(&first, &second) {
            Ok((shader, size)) => {
                first.truncate(size);
                second.truncate(shader.size);
                self.translated += 1;
                self.origins.add(self.translated, &[&first, &second]);
                renegadelog::counts::SHADERS.add(1);
                let size = size + shader.size;
                renegadelog::debug!(Shader, "Translated shader {}, a double vertex program, {size} bytes", self.translated);
                Some((self.translated, Rc::new(shader)))
            }
            Err(error) => {
                const PIECE: usize = 0x100;
                first.truncate(PIECE);
                second.truncate(PIECE);
                self.report(format!("a double vertex shader: {error}"));
                None
            }
        };
        self.doubles.insert(places, Double { first: first.into(), second: second.into(), shader: shader.clone() });
        shader.ok_or_else(|| UNTRANSLATED.into())
    }
}
