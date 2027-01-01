// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/geometry.rs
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

//! What draws with a geometry program need, see `shader::geometry`.

use super::*;

/// Names the buffers with vertices for the renderer. No guest memory is there.
const PULLED: u64 = 0xffff_0000_0000_0000;

/// The vertices of each primitive and how many corners it has, also for those with neighbors, which only geometry
/// programs know.
pub(super) fn assemble_for(kind: u32, vertices: &[u32], restart: Option<u32>) -> Result<(u32, Vec<u32>), String> {
    let corners = match kind {
        0xa | 0xb => 4,
        0xc => 6,
        _ => {
            let (topology, list) = assemble(kind, vertices, restart)?;
            return Ok((shader::corners(topology), list));
        }
    };
    let mut out = Vec::new();
    for v in vertices.split(|&v| Some(v) == restart) {
        match kind {
            // Each line of a strip has the ones before and after it as neighbors.
            0xb => v.windows(corners).for_each(|w| out.extend_from_slice(w)),
            _ => out.extend_from_slice(&v[..v.len() / corners * corners]),
        }
    }
    Ok((corners as u32, out))
}

/// The buffer with the corners of all primitives and the attributes of all vertices.
pub(super) fn pulled(indices: &[u32], vertices: &[u8], instance: u32) -> Storage {
    let mut data = Vec::with_capacity(4 + indices.len() * 4 + vertices.len());
    data.extend_from_slice(&(indices.len() as u32).to_le_bytes());
    indices.iter().for_each(|i| data.extend_from_slice(&i.to_le_bytes()));
    data.extend_from_slice(vertices);
    named(data, instance)
}

/// A buffer that the vertex stage reads by itself.
pub(super) fn named(data: Vec<u8>, instance: u32) -> Storage {
    // A few places are enough, as draws that wait keep their buffer.
    Storage { at: PULLED + (instance as u64 & 7) * 0x1000, size: data.len() as u32, data: Some(data), kept: None, parts: Vec::new(), patch: None }
}
