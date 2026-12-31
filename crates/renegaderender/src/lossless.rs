// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lossless.rs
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

//! Frame generation with the shaders of Lossless Scaling, a program that people buy for themselves. Nothing of it is part of
//! Renegade. The user says where their own `Lossless.dll` is, and its shaders are read and translated while Renegade runs.
//!
//! What they do: the brightness of a picture is made smaller again and again, and each size becomes a few features. From the
//! smallest size to the largest these say how things move between two pictures, which gets finer each time. Three pictures in a
//! row tell what stands still, like text on top of the game. In the end both pictures are moved towards each other and mixed.

mod code;
mod library;
mod sharpen;
mod steps;
mod translate;

pub use steps::{Levels, Lossless};

use code::Needs;
use library::Library;

/// The number of each shader in the DLL, and how many textures and images it has.
mod number {
    pub const SIZES: (u32, u32, u32) = (255, 1, 7);
    pub const MIX: (u32, u32, u32) = (256, 5, 1);
    /// The features of a size.
    pub const FEATURES: [(u32, u32, u32); 4] = [(267, 1, 2), (268, 2, 2), (269, 2, 4), (270, 4, 4)];
    /// What stands still.
    pub const STILL: [(u32, u32, u32); 5] = [(275, 12, 2), (276, 2, 2), (277, 2, 2), (278, 2, 2), (279, 2, 6)];
    pub const COMPARE: (u32, u32, u32) = (257, 9, 3);
    /// How things move.
    pub const WAY: [(u32, u32, u32); 4] = [(259, 3, 4), (260, 4, 4), (261, 4, 4), (262, 6, 1)];
    /// The same for what is behind something else.
    pub const OTHER: [(u32, u32, u32); 4] = [(263, 3, 4), (264, 4, 4), (265, 4, 4), (266, 6, 1)];
    /// Which of both to believe.
    pub const TRUST: [(u32, u32, u32); 5] = [(258, 10, 2), (271, 2, 2), (272, 2, 2), (273, 2, 2), (274, 3, 1)];
}

/// Features are between 0 and 1, and get cut off there. How things move needs more room.
const NEAR: &str = "rgba8unorm";
const FAR: &str = "rgba16float";

struct Shader {
    needs: Needs,
    code: String,
    /// Whether it makes what is not cut off.
    far: bool,
}

/// All shaders, translated.
pub struct Shaders {
    sizes: Shader,
    mix: Shader,
    compare: Shader,
    features: Vec<Shader>,
    still: Vec<Shader>,
    way: Vec<Shader>,
    other: Vec<Shader>,
    trust: Vec<Shader>,
}

impl Shaders {
    /// Reads a DLL, which has to be a version that has these shaders.
    pub fn read(file: &[u8]) -> Result<Shaders, String> {
        let library = Library::read(file).ok_or("This is not a DLL that Renegade can read")?;
        let one = |(number, textures, images): (u32, u32, u32), format: &'static str| {
            let unknown = || "This version of Lossless.dll is not known. 3.3 works".to_string();
            let words = library.shader(number).ok_or_else(unknown)?;
            let (needs, code) = translate::translate(words, format).map_err(|code| {
                renegadelog::debug!(Gpu, "Shader {number} of Lossless.dll has the unknown instruction {code}");
                unknown()
            })?;
            if (needs.textures, needs.images) != (textures, images) {
                return Err(unknown());
            }
            Ok(Shader { needs, code, far: format == FAR })
        };
        // The last step of these makes what is not cut off.
        let ends_far = |all: &[(u32, u32, u32)]| {
            let last = all.len() - 1;
            all.iter().enumerate().map(|(i, &n)| one(n, if i == last { FAR } else { NEAR })).collect::<Result<Vec<_>, _>>()
        };
        let near = |all: &[(u32, u32, u32)]| all.iter().map(|&n| one(n, NEAR)).collect::<Result<Vec<_>, _>>();
        Ok(Shaders {
            sizes: one(number::SIZES, NEAR)?,
            mix: one(number::MIX, NEAR)?,
            compare: one(number::COMPARE, NEAR)?,
            features: near(&number::FEATURES)?,
            still: near(&number::STILL)?,
            way: ends_far(&number::WAY)?,
            other: ends_far(&number::OTHER)?,
            trust: ends_far(&number::TRUST)?,
        })
    }
}
