// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/nvdec.rs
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

//! The part that decodes films. A program sets registers to where things are, and starts it once for every picture.

use crate::commands::Commands;
use crate::registers::Registers;
use crate::surface::{Kind, Target};
use crate::{h264, h265, load, vp8, vp9, Memory};

/// What a codec keeps from picture to picture. A program has one of these parts for each film.
#[derive(Default)]
enum Codec {
    #[default]
    None,
    H264(Box<h264::Film>),
    H265(Box<h265::Film>),
    Vp8(Box<vp8::Film>),
    Vp9(Box<vp9::Film>),
}

#[derive(Default)]
pub struct Nvdec {
    commands: Commands,
    registers: Registers,
    codec: Codec,
}

const APPLICATION: u32 = 0x200;
const SETUP: u32 = 0x404;
const STREAM: u32 = 0x408;
const LUMA: u32 = 0x430;
const CHROMA: u32 = 0x474;

/// What a codec gets for a picture.
pub(crate) struct Work<'a> {
    pub memory: &'a dyn Memory,
    pub registers: &'a Registers,
    /// The structure that describes the picture.
    pub setup: Vec<u8>,
}

impl Work<'_> {
    pub fn stream(&self, size: u32) -> Option<Vec<u8>> {
        load(self.memory, self.registers.address(STREAM), size as usize)
    }

    /// Where one of the 17 pictures is that a film can keep.
    pub fn target(&self, index: usize, pitch: usize, block: u32) -> Target {
        let at = |base: u32| self.registers.address(base + index.min(16) as u32 * 4);
        Target { luma: at(LUMA), chroma: at(CHROMA), pitch, kind: Kind::Blocks(block) }
    }
}

/// Blocks are written as 0 for two rows of 8 lines, 1 for four, and so on.
pub(crate) fn block(format: u32) -> u32 {
    (format >> 2 & 7) + 1
}

impl Nvdec {
    /// Runs a list of commands. An error says what could not be decoded.
    pub fn run(&mut self, words: &[u32], memory: &dyn Memory) -> Result<(), String> {
        let Nvdec { commands, registers, codec } = self;
        let mut result = Ok(());
        commands.run(words, |method, value| {
            if registers.write(method, value) {
                let done = decode(codec, registers, memory);
                result = std::mem::replace(&mut result, Ok(())).and(done);
            }
        });
        result
    }
}

fn decode(codec: &mut Codec, registers: &Registers, memory: &dyn Memory) -> Result<(), String> {
    /// More than the largest of the structures.
    const SETUP_SIZE: usize = 0x400;
    const H264: u32 = 3;
    const VP8: u32 = 5;
    const H265: u32 = 7;
    const VP9: u32 = 9;
    let setup = load(memory, registers.address(SETUP), SETUP_SIZE).ok_or("The description of a picture is not there")?;
    let work = Work { memory, registers, setup };
    let application = registers.get(APPLICATION);
    loop {
        return match (application, &mut *codec) {
            (H264, Codec::H264(film)) => film.decode(&work),
            (H265, Codec::H265(film)) => film.decode(&work),
            (VP8, Codec::Vp8(film)) => film.decode(&work),
            (VP9, Codec::Vp9(film)) => film.decode(&work),
            (H264, _) => {
                *codec = Codec::H264(Box::default());
                continue;
            }
            (H265, _) => {
                *codec = Codec::H265(Box::default());
                continue;
            }
            (VP8, _) => {
                *codec = Codec::Vp8(Box::default());
                continue;
            }
            (VP9, _) => {
                *codec = Codec::Vp9(Box::default());
                continue;
            }
            _ => Err(format!("Films of kind {application} cannot be decoded yet")),
        };
    }
}
