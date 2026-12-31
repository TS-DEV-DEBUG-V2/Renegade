// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/compute.rs
//   Part of: renegademaxwell - the guest's GPU: command engines, textures and shader translation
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

//! Whole programs for compute jobs.

use super::*;

/// The sizes that a job is launched with, which shaders do not know themselves.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, Serialize, Deserialize)]
pub struct Group {
    pub size: [u32; 3],
    /// Bytes that the group shares.
    pub shared: u32,
}

pub fn link_compute(shader: &Shader, purpose: &Purpose, group: Group) -> Program {
    let declared = declare(&[(Stage::Compute, shader, 'c')], purpose);
    let mut w = declared.wgsl;
    if shader.shared.is_used() {
        let words = group.shared.div_ceil(4).max(1);
        writeln!(w, "var<workgroup> shared_words: array<{}, {words}>;", shader.shared.word()).unwrap();
        let size = format!("{}u", words * 4);
        let region = memory::Region { words: "shared_words".into(), start: "0u".into(), size };
        w += &memory::functions("shared", &[region], &shader.shared);
    }
    let [x, y, z] = group.size.map(|s| s.max(1));
    writeln!(w, "@compute @workgroup_size({x}, {y}, {z})").unwrap();
    writeln!(w, "fn compute(@builtin(local_invocation_id) local_id: vec3u, @builtin(workgroup_id) group_id: vec3u) {{").unwrap();
    w += "ckeep();\n";
    shader.locals(&mut w);
    w += &shader.body.replace(EXIT, "return;");
    w += "}\n";
    Program { wgsl: w, bindings: declared.bindings, attributes: Vec::new(), colors: 0, origin: None }
}
