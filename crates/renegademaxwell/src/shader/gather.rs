// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/gather.rs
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

//! Gathers with an offset of its own for each of the 4 pixels, which the host does not have in this form.

use super::*;

impl Translator<'_> {
    /// `offsets` are two registers with two offsets each, and a byte for each number.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn gather_four(
        &mut self,
        handle: Handle,
        shape: Shape,
        component: u32,
        at: &[u32],
        layer: Option<u32>,
        reference: Option<u32>,
        offsets: [u32; 2],
    ) {
        let sampling = if reference.is_some() { Sampling::Compare } else { Sampling::Plain };
        let function = self.sample(handle, shape, sampling, Action::Gather(component), true);
        let mut places: Vec<String> = at.iter().map(|&r| self.float(r)).collect();
        places.resize(3, "0.5".into());
        let layer = layer.map_or("0u".into(), |r| format!("({} & 0xffffu)", self.reg(r)));
        let reference = reference.map_or("0.0".into(), |r| self.float(r));
        let [first, second] = offsets.map(|r| self.reg(r));
        self.emit(format_args!("{{ let offsets = vec4u({first}, {first} >> 16u, {second}, {second} >> 16u); var t: vec4u;"));
        self.emit(format_args!("for (var i = 0u; i < 4u; i += 1u) {{"));
        self.emit(format_args!("let offset = vec3i(extractBits(bitcast<vec2i>(vec2u(offsets[i], offsets[i] >> 8u)), 0u, 6u), 0);"));
        // The last one of a gather is the pixel at the place itself.
        let places = places.join(", ");
        self.emit(format_args!("t[i] = {function}(vec3f({places}), {layer}, 0.0, {reference}, offset, vec3f(), vec3f()).w; }}"));
    }
}
