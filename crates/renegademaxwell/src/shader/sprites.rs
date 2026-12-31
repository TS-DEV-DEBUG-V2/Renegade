// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/sprites.rs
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

//! Points that are larger than a pixel, or whose pixels want to know where in the point they are. Hosts only have points
//! of one pixel, so each becomes a square of two triangles. That is what a geometry program could do as well, so this is
//! one, only that it is not made of instructions.

use super::*;

/// Where in a point a pixel is, from 0 to 1 in both directions.
const PLACE: u32 = 0x2e0;
/// How large vertex programs want a point to be.
const SIZE: u32 = 0x6c;
/// Marks where the program goes, which depends on what the other stages have.
const SPRITE: &str = "@sprite@";
/// What stands for the code of such a program. The last byte says whether the vertex program knows the size.
const NAME: &[u8; 15] = b"Renegade sprite";

/// Numbers that come after those of all points: how far apart pixels are in both directions, the size, and whether places
/// are counted from the top.
pub const SPRITE_WORDS: usize = 4;

/// The code of the program that makes squares of points.
pub fn sprite_code(has_sizes: bool) -> Vec<u8> {
    [&NAME[..], &[has_sizes as u8]].concat()
}

/// The program itself, if this is its code.
pub(super) fn sprite(code: &[u8]) -> Option<Shader> {
    let has_sizes = *code.strip_prefix(NAME)?.first()? != 0;
    let mut header = [0; 20];
    // Strips of triangles, with 4 vertices.
    (header[3], header[4]) = (7 << 24, 4);
    let reads = (0..4).map(|c| POSITION + c * 4).chain(has_sizes.then_some(SIZE)).collect();
    Some(Shader { body: format!("{SPRITE}{EXIT}"), reads, geometry: Geometry::new(&header), size: code.len(), ..Shader::default() })
}

/// Puts the program into the text. `names` are the outputs that vertices have, and `passed` the vectors for the pixels.
pub(super) fn fill(body: &str, names: &BTreeSet<u32>, passed: &BTreeSet<u32>) -> String {
    if !body.contains(SPRITE) {
        return body.into();
    }
    let wanted: BTreeSet<u32> = passed.iter().flat_map(|i| (0..4).map(move |c| GENERIC + i * 16 + c * 4)).collect();
    let x = POSITION;
    let (y, w) = (x + 4, x + 12);
    let size = if names.contains(&SIZE) { format!("bitcast<f32>(taken[0].o{SIZE})") } else { "bitcast<f32>(pulled[n - 1u])".into() };
    let mut out = String::from("let n = pulled[0];\nlet pixel = vec2f(bitcast<f32>(pulled[n - 3u]), bitcast<f32>(pulled[n - 2u]));\n");
    // None is smaller than a pixel, or it could be between all of them.
    writeln!(out, "let size = max({size}, 1.0);\nfor (var i = 0u; i < 4u; i += 1u) {{").unwrap();
    out += "let corner = vec2f(f32(i & 1u), f32(i >> 1u));\n";
    writeln!(out, "let away = (corner - 0.5) * size * pixel * bitcast<f32>(taken[0].o{w});").unwrap();
    for o in names.iter().filter(|&o| wanted.contains(o) || (x..=w).contains(o)) {
        writeln!(out, "o{o} = taken[0].o{o};").unwrap();
    }
    writeln!(out, "o{x} = bitcast<u32>(bitcast<f32>(o{x}) + away.x);\no{y} = bitcast<u32>(bitcast<f32>(o{y}) + away.y);").unwrap();
    if wanted.contains(&PLACE) {
        writeln!(out, "o{PLACE} = bitcast<u32>(corner.x);").unwrap();
        writeln!(out, "o{} = bitcast<u32>(select(1.0 - corner.y, corner.y, pulled[n] != 0u));", PLACE + 4).unwrap();
    }
    out += "@emit@\n}\n";
    body.replace(SPRITE, &out)
}

impl Translator<'_> {
    /// Where in its point a pixel is.
    pub(super) fn place_in_point(&mut self, at: u32) -> Option<String> {
        if !(PLACE..PLACE + 8).contains(&at) {
            return None;
        }
        self.out.reads.insert(at);
        self.out.linear.insert((at - GENERIC) / 16);
        Some(format!("in{}[{}]", (at - GENERIC) / 16, at / 4 % 4))
    }
}

impl Shader {
    /// Whether it asks where in a point its pixels are.
    pub fn looks_into_points(&self) -> bool {
        self.reads.range(PLACE..PLACE + 8).next().is_some()
    }

    /// Whether it says how large points are.
    pub fn has_sizes(&self) -> bool {
        self.writes.contains(&SIZE)
    }
}
