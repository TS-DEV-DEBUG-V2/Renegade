// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/origin.rs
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

//! What a program was made from: the code of the guest, and everything else that decides what comes out. It stays the
//! same when the translator gets better, so all programs of a game can be made again then, before the game needs them.

use std::sync::{Arc, Mutex};

use serde::{Deserializer, Serializer};

use super::*;

/// Another number for every change in what this means, as old ones cannot be used then.
pub const VERSION: u32 = 1;

/// The code itself, or `T` for something that stands for it.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Origin<T = Arc<[u8]>> {
    /// In the order in which they run. Two vertex programs are two parts of one.
    pub codes: Vec<(Stage, T)>,
    /// The corners of what goes into the stages between vertices and pixels.
    pub corners: u32,
    pub grid: Option<Grid>,
    pub group: Option<Group>,
    /// What gets recorded, if this only records points.
    pub recorded: Option<Vec<Recorded>>,
    pub purpose: Purpose,
}

impl<T> Origin<T> {
    pub fn draw(codes: Vec<(Stage, T)>, corners: u32, grid: Option<Grid>, purpose: Purpose) -> Origin<T> {
        Origin { codes, corners, grid, group: None, recorded: None, purpose }
    }

    /// The same with something else in the place of each code. `None` if that is missing for one.
    pub fn with<U>(&self, mut other: impl FnMut(&T) -> Option<U>) -> Option<Origin<U>> {
        Some(Origin {
            codes: self.codes.iter().map(|(stage, code)| Some((*stage, other(code)?))).collect::<Option<_>>()?,
            corners: self.corners,
            grid: self.grid,
            group: self.group,
            recorded: self.recorded.clone(),
            purpose: self.purpose.clone(),
        })
    }
}

impl Origin {
    /// Makes the program again.
    pub fn program(&self) -> Result<Program, String> {
        let of = |stage| self.codes.iter().filter(move |c| c.0 == stage).map(|c| &c.1[..]);
        let one = |stage| of(stage).next().map(|code| translate(stage, code)).transpose();
        if let Some(group) = self.group {
            let shader = one(Stage::Compute)?.ok_or("a job without a program")?;
            return Ok(link_compute(&shader, &self.purpose, group));
        }
        let vertex = match of(Stage::Vertex).collect::<Vec<_>>()[..] {
            [code] => translate(Stage::Vertex, code)?,
            [first, second] => translate_pair(first, second)?.0,
            _ => return Err("a program without a vertex stage".into()),
        };
        if let Some(recorded) = &self.recorded {
            return Ok(link_feedback(&vertex, &self.purpose, recorded));
        }
        let fragment = one(Stage::Fragment)?.unwrap_or_else(Shader::nothing);
        let (control, evaluation, geometry) = (one(Stage::Control)?, one(Stage::Evaluation)?, one(Stage::Geometry)?);
        let between = match (&evaluation, self.grid, &geometry) {
            (Some(evaluation), Some(grid), _) => {
                Between::Tessellation(Tessellation { control: control.as_ref(), evaluation, grid, corners: self.corners })
            }
            (_, _, Some(geometry)) => Between::Geometry(geometry, self.corners),
            _ => Between::Nothing,
        };
        Ok(link_all(&vertex, between, &fragment, &self.purpose))
    }
}

/// The bits of an attribute, of which there are only a few kinds.
pub(super) mod bits {
    use super::*;

    pub fn serialize<S: Serializer>(bits: &&'static [u32], to: S) -> Result<S::Ok, S::Error> {
        bits.serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<&'static [u32], D::Error> {
        static KNOWN: Mutex<BTreeSet<&'static [u32]>> = Mutex::new(BTreeSet::new());
        let bits = Vec::<u32>::deserialize(from)?;
        if bits.len() > 4 || bits.iter().any(|&b| !(1..=32).contains(&b)) {
            return Err(serde::de::Error::custom("bits of an unknown attribute"));
        }
        let mut known = KNOWN.lock().unwrap();
        if let Some(same) = known.get(&bits[..]) {
            return Ok(same);
        }
        let new: &'static [u32] = Box::leak(bits.into_boxed_slice());
        known.insert(new);
        Ok(new)
    }
}
