// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/points.rs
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

//! Attributes that a shader wrote. Their buffers are still with the renderer, so vertex programs read them there, which
//! is far quicker than waiting for them and handing them back.

use serde::{Deserialize, Serialize};

/// An attribute that comes from a storage buffer.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Point {
    pub attribute: u32,
    /// Words from one vertex to the next.
    pub stride: u32,
    /// Bits of the components, and the number that formats of attributes have for what is in them.
    #[serde(with = "super::origin::bits")]
    pub bits: &'static [u32],
    pub kind: u32,
    /// Whether the first and the third component change places.
    pub reversed: bool,
    /// Whether it is new for each instance instead.
    pub instanced: bool,
}

impl Point {
    /// One component from its word.
    fn component(&self, i: usize) -> String {
        let Some(&bits) = self.bits.get(i) else {
            let one = if matches!(self.kind, 3 | 4) { "1u" } else { "0x3f800000u" };
            return if i == 3 { one.into() } else { "0u".into() };
        };
        let before: u32 = self.bits[..i].iter().sum();
        let word = format!("a{}g[at + {}u]", self.attribute, before / 32);
        let v = format!("extractBits({word}, {}u, {bits}u)", before % 32);
        let signed = format!("extractBits(bitcast<i32>({word}), {}u, {bits}u)", before % 32);
        let most = ((1u64 << bits) - 1) as u32;
        match self.kind {
            1 => format!("bitcast<u32>(max(f32({signed}) / {:?}, -1.0))", (most >> 1) as f32),
            2 => format!("bitcast<u32>(f32({v}) / {:?})", most as f32),
            3 => format!("bitcast<u32>({signed})"),
            5 => format!("bitcast<u32>(f32({v}))"),
            6 => format!("bitcast<u32>(f32({signed}))"),
            7 if bits < 32 => format!("bitcast<u32>(unpack2x16float({v} << {}u).x)", if bits == 16 { 0 } else { 15 - bits }),
            _ => v,
        }
    }

    /// The function that reads it, whose buffer starts with the vertex that has the number 0.
    pub(super) fn function(&self) -> String {
        let mut parts = [0, 1, 2, 3].map(|i| self.component(i));
        if self.reversed {
            parts.swap(0, 2);
        }
        let i = self.attribute;
        format!("fn point{i}(index: u32) -> vec4u {{ let at = u.a{i}b.x + index * {}u; return vec4u({}); }}\n", self.stride, parts.join(", "))
    }
}

/// The start of a vertex program that has some of its attributes in buffers.
pub(super) fn read(points: &[Point]) -> String {
    points.iter().map(|p| format!("let in{0} = point{0}({1});\n", p.attribute, if p.instanced { "instance" } else { "index" })).collect()
}

/// The attributes that are not in buffers.
pub(super) fn others(attributes: Vec<u32>, points: &[Point]) -> Vec<u32> {
    attributes.into_iter().filter(|a| points.iter().all(|p| p.attribute != *a)).collect()
}
