// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/sprites.rs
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

//! Draws of points that need more than the host's points, see `shader::sprites`.

use super::*;

/// The programs that make squares of points, with sizes from the draw and from the vertex program.
#[derive(Default)]
pub(super) struct Sprites([Option<(usize, Rc<Shader>)>; 2]);

const POINT_SIZE: usize = 0x546;
/// Whether the vertex program may say how large a point is.
const OWN_SIZES: usize = 0x644;
/// The corner that places in a point are counted from.
const ORIGIN: usize = 0x581;

impl ThreeD {
    /// The program that has to come between vertices and pixels of this draw, if it has such points.
    pub(super) fn sprite(&mut self, r: &Registers, host: &mut dyn Host) -> Result<Option<(usize, Rc<Shader>)>, String> {
        let is_plain = [0x820, 0x830, 0x840].iter().all(|&stage| r[stage] & 1 == 0) && !feedback::is_on(r);
        if r[0x586] & 0xffff != 0 || !is_plain || self.counted.has_number() {
            return Ok(None);
        }
        let vertex = self.vertex_shader(r, host)?.1;
        let has_sizes = r[OWN_SIZES] & 1 != 0 && vertex.has_sizes();
        let is_large = has_sizes || float(r, POINT_SIZE) > 1.0;
        if vertex.writes_layer() || !is_large && !self.shader(r, host, Stage::Fragment, 0x850)?.1.looks_into_points() {
            return Ok(None);
        }
        if self.sprites.0[has_sizes as usize].is_none() {
            let code = shader::sprite_code(has_sizes);
            self.translated += 1;
            self.origins.add(self.translated, &[&code]);
            self.sprites.0[has_sizes as usize] = Some((self.translated, Rc::new(shader::translate(Stage::Geometry, &code)?)));
        }
        Ok(self.sprites.0[has_sizes as usize].clone())
    }
}

/// What the program has to know, which comes after the numbers of the points.
pub(super) fn words(r: &Registers) -> [u32; shader::SPRITE_WORDS] {
    const FROM_TOP: u32 = 4;
    let apart = |scale: usize| if float(r, scale) != 0.0 { 1.0 / float(r, scale) } else { 0.0 };
    [apart(0x280).to_bits(), apart(0x281).to_bits(), r[POINT_SIZE], r[ORIGIN] & FROM_TOP]
}
