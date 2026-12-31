// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lossless/code.rs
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

//! Reads the instructions of compiled shaders, as Microsoft documents them for shader model 5.

/// Where a value is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Temp(u32),
    Literal([u32; 4]),
    Constant(u32),
    Texture(u32),
    Sampler(u32),
    Image(u32),
    /// Memory that a group shares.
    Shared,
    /// The number of the run, and the same in its group.
    Run,
    InGroup,
    Nothing,
}

#[derive(Clone, Copy, Debug)]
pub struct Operand {
    pub place: Place,
    /// Which part each of the four comes from.
    pub parts: [u8; 4],
    /// Which parts are written.
    pub mask: u8,
    pub is_negative: bool,
    pub is_absolute: bool,
}

#[derive(Clone, Debug)]
pub struct Instruction {
    pub code: u32,
    /// The first word, which has some more settings.
    pub word: u32,
    pub offset: [i32; 2],
    pub operands: Vec<Operand>,
}

/// What the shader has to be given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub constants: u32,
    pub textures: u32,
    pub samplers: u32,
    pub images: u32,
    /// How many words a group shares, and how many of them each element has.
    pub shared: (u32, u32),
    pub temps: u32,
    pub group: [u32; 3],
}

struct Words<'a>(&'a [u32]);

impl Words<'_> {
    fn next(&mut self) -> Option<u32> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn operand(&mut self) -> Option<Operand> {
        let word = self.next()?;
        let more = if word >> 31 != 0 { self.next()? } else { 0 };
        let change = if more & 63 == 1 { more >> 6 & 255 } else { 0 };
        let mut parts = [0, 1, 2, 3];
        let mut mask = 15;
        if word & 3 == 2 {
            match word >> 2 & 3 {
                0 => mask = (word >> 4 & 15) as u8,
                1 => parts = [0, 1, 2, 3].map(|i| (word >> (4 + 2 * i) & 3) as u8),
                _ => parts = [(word >> 4 & 3) as u8; 4],
            }
        }
        let kind = word >> 12 & 255;
        let place = if kind == 4 {
            match word & 3 {
                1 => Place::Literal([self.next()?; 4]),
                2 => Place::Literal([self.next()?, self.next()?, self.next()?, self.next()?]),
                _ => return None,
            }
        } else {
            let mut index = [0; 3];
            for (i, index) in index.iter_mut().enumerate().take((word >> 20 & 3) as usize) {
                // Only fixed places. Nothing here looks at others.
                if word >> (22 + 3 * i) & 7 != 0 {
                    return None;
                }
                *index = self.next()?;
            }
            match kind {
                0 => Place::Temp(index[0]),
                6 => Place::Sampler(index[0]),
                7 => Place::Texture(index[0]),
                8 if index[0] == 0 => Place::Constant(index[1]),
                13 => Place::Nothing,
                30 => Place::Image(index[0]),
                31 if index[0] == 0 => Place::Shared,
                32 => Place::Run,
                34 => Place::InGroup,
                _ => return None,
            }
        };
        Some(Operand { place, parts, mask, is_negative: change & 1 != 0, is_absolute: change & 2 != 0 })
    }
}

/// The settings and the instructions. `None` for anything that is not known.
pub fn read(words: &[u32]) -> Option<(Needs, Vec<Instruction>)> {
    const COMPUTE: u32 = 5;
    const MOST_TEMPS: u32 = 256;
    if words.first()? >> 16 != COMPUTE {
        return None;
    }
    let mut left = words.get(2..)?;
    let mut needs = Needs::default();
    let mut all = Vec::new();
    while let Some(&word) = left.first() {
        let code = word & 0x7ff;
        // Tables of numbers, which none of the steps needs.
        if code == 53 {
            return None;
        }
        let length = (word >> 24 & 127).max(1) as usize;
        let mut words = Words(left.get(1..length)?);
        left = &left[length..];
        let mut offset = [0; 2];
        let mut more = word;
        while more >> 31 != 0 {
            more = words.next()?;
            if more & 63 == 1 {
                // Four bits each, with a sign.
                offset = [9, 13].map(|at| (more << (28 - at)) as i32 >> 28);
            }
        }
        match code {
            // Input registers and general settings.
            95 | 106 => {}
            88 => needs.textures = needs.textures.max(at(words.operand()?.place)? + 1),
            90 => needs.samplers = needs.samplers.max(at(words.operand()?.place)? + 1),
            156 => needs.images = needs.images.max(at(words.operand()?.place)? + 1),
            89 => needs.constants = needs.constants.max(at(words.operand()?.place)?),
            104 => needs.temps = words.next().filter(|&t| t <= MOST_TEMPS)?,
            155 => needs.group = [words.next()?, words.next()?, words.next()?],
            160 => {
                words.operand()?;
                let (bytes, count) = (words.next()?, words.next()?);
                needs.shared = (bytes / 4 * count, bytes / 4);
            }
            _ => {
                let mut operands = Vec::new();
                while !words.0.is_empty() {
                    operands.push(words.operand()?);
                }
                all.push(Instruction { code, word, offset, operands });
            }
        }
    }
    let is_sensible = needs.textures <= 16 && needs.images <= 8 && needs.samplers <= 4 && needs.shared.0 <= 4096;
    (is_sensible && needs.constants <= 16 && needs.group.iter().all(|&g| (1..=64).contains(&g))).then_some((needs, all))
}

fn at(place: Place) -> Option<u32> {
    match place {
        Place::Texture(at) | Place::Sampler(at) | Place::Image(at) | Place::Constant(at) => Some(at),
        _ => None,
    }
}
