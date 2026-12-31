// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/origins.rs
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

//! Keeps the shaders of a game as the game has them, next to the cache of translated ones. That one is of no use any more
//! when the translator changes, but from this everything can be made again before the game starts.
//!
//! Each line is a piece of code, a program or a pipeline, and new ones only ever come at the end. Those that others need
//! come first, and are called by how many of their kind were before them.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use renegademaxwell::shader::{Origin, Program, ORIGINS};
use serde::{Deserialize, Serialize};

use super::builder::Recipe;

#[derive(Serialize, Deserialize)]
enum Line {
    Version(u32),
    /// As hexadecimal digits.
    Code(String),
    Program(Origin<u32>),
    Pipeline(u32, Recipe),
}

pub(super) struct Origins(Mutex<Writer>);

struct Writer {
    file: File,
    codes: HashMap<Arc<[u8]>, u32>,
    programs: HashMap<Origin<u32>, u32>,
    pipelines: HashSet<(u32, Recipe)>,
}

/// What is in such a file.
#[derive(Default)]
pub(super) struct Known {
    programs: Vec<Origin>,
    pipelines: Vec<(u32, Recipe)>,
}

impl Origins {
    /// `None` if the file cannot be used, which only costs time.
    pub fn open(path: &Path) -> Option<(Origins, Known)> {
        let opened = Origins::try_open(path);
        opened.map_err(|e| renegadelog::warn!(Gpu, "The shaders of the game cannot be kept in {}: {e}", path.display())).ok()
    }

    fn try_open(path: &Path) -> std::io::Result<(Origins, Known)> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        let (mut codes, mut programs, mut known): (Vec<Arc<[u8]>>, Vec<Origin<u32>>, _) = (Vec::new(), Vec::new(), Known::default());
        // Everything up to here can stay.
        let mut good = 0;
        for text in data.split_inclusive(|&b| b == b'\n') {
            let line = text.strip_suffix(b"\n").and_then(|t| serde_json::from_slice::<Line>(t).ok());
            match line {
                Some(Line::Version(ORIGINS)) if good == 0 => {}
                Some(Line::Code(digits)) if good != 0 => match bytes(&digits) {
                    Some(code) => codes.push(code.into()),
                    None => break,
                },
                Some(Line::Program(program)) if good != 0 => match program.with(|&i| codes.get(i as usize).cloned()) {
                    Some(whole) => {
                        known.programs.push(whole);
                        programs.push(program);
                    }
                    None => break,
                },
                Some(Line::Pipeline(program, recipe)) if (program as usize) < programs.len() => known.pipelines.push((program, recipe)),
                _ => break,
            }
            good += text.len();
        }
        file.set_len(good as u64)?;
        file.seek(SeekFrom::End(0))?;
        let mut writer = Writer {
            file,
            codes: codes.into_iter().zip(0..).collect(),
            programs: programs.into_iter().zip(0..).collect(),
            pipelines: known.pipelines.iter().cloned().collect(),
        };
        if good == 0 {
            writer.write(&Line::Version(ORIGINS))?;
        }
        Ok((Origins(Mutex::new(writer)), known))
    }

    pub fn add(&self, origin: &Origin, recipe: &Recipe) {
        if let Err(error) = self.0.lock().unwrap().add(origin, recipe) {
            renegadelog::debug!(Gpu, "A shader of the game was not kept: {error}");
        }
    }
}

impl Writer {
    fn add(&mut self, origin: &Origin, recipe: &Recipe) -> std::io::Result<()> {
        for (_, code) in &origin.codes {
            if !self.codes.contains_key(code) {
                self.write(&Line::Code(code.iter().map(|b| format!("{b:02x}")).collect()))?;
                self.codes.insert(code.clone(), self.codes.len() as u32);
            }
        }
        let Some(short) = origin.with(|code| self.codes.get(code).copied()) else { return Ok(()) };
        let number = match self.programs.get(&short) {
            Some(&number) => number,
            None => {
                self.write(&Line::Program(short.clone()))?;
                let number = self.programs.len() as u32;
                self.programs.insert(short, number);
                number
            }
        };
        let pipeline = (number, recipe.clone());
        if !self.pipelines.contains(&pipeline) {
            self.write(&Line::Pipeline(number, recipe.clone()))?;
            self.pipelines.insert(pipeline);
        }
        Ok(())
    }

    fn write(&mut self, line: &Line) -> std::io::Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        self.file.write_all(&text)
    }
}

impl Known {
    pub fn len(&self) -> usize {
        self.pipelines.len()
    }

    /// Translates everything with this many threads. Leaves out what cannot be translated any more.
    pub fn translate(self, threads: usize) -> Vec<(Arc<Program>, Recipe)> {
        let size = self.programs.len().div_ceil(threads.max(1)).max(1);
        let make = |some: &[Origin]| some.iter().map(|o| o.program().ok().map(Arc::new)).collect::<Vec<_>>();
        let programs: Vec<_> = std::thread::scope(|scope| {
            let parts: Vec<_> = self.programs.chunks(size).map(|some| scope.spawn(move || make(some))).collect();
            // One that crashed has none of its programs, but the others keep their numbers.
            let lengths = self.programs.chunks(size).map(<[_]>::len);
            parts.into_iter().zip(lengths).flat_map(|(part, n)| part.join().unwrap_or_else(|_| vec![None; n])).collect()
        });
        self.pipelines.into_iter().filter_map(|(number, recipe)| Some((programs[number as usize].clone()?, recipe))).collect()
    }
}

/// `None` if these are not digits of whole bytes.
fn bytes(digits: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16);
    let pairs = digits.as_bytes().chunks(2);
    pairs.map(|p| Some((digit(p[0])? << 4 | digit(*p.get(1)?)?) as u8)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use renegademaxwell::shader::{Purpose, Stage};

    fn origin(codes: &[(Stage, &[u8])]) -> Origin {
        Origin::draw(codes.iter().map(|&(stage, code)| (stage, code.into())).collect(), 0, None, Purpose::default())
    }

    #[test]
    fn keeps_what_is_whole() {
        let path = std::env::temp_dir().join(format!("renegade-origins-{}", std::process::id()));
        let one = origin(&[(Stage::Vertex, &[1, 2, 0xfe]), (Stage::Fragment, &[3])]);
        let two = origin(&[(Stage::Compute, &[3])]);
        let (origins, known) = Origins::try_open(&path).unwrap();
        assert_eq!(known.len(), 0);
        for origin in [&one, &two, &one] {
            origins.add(origin, &Recipe::Job);
        }
        drop(origins);
        let (origins, known) = Origins::try_open(&path).unwrap();
        assert_eq!(known.programs, [one.clone(), two.clone()]);
        assert_eq!(known.pipelines, [(0, Recipe::Job), (1, Recipe::Job)]);
        // Nothing that is there already is written again.
        let length = std::fs::metadata(&path).unwrap().len();
        origins.add(&two, &Recipe::Job);
        drop(origins);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), length);
        // The last line was not written to its end.
        OpenOptions::new().write(true).open(&path).unwrap().set_len(length - 3).unwrap();
        let (origins, known) = Origins::try_open(&path).unwrap();
        assert_eq!((known.programs.len(), known.len()), (2, 1));
        drop(origins);
        std::fs::remove_file(path).unwrap();
        // This is no real code, so it has no program.
        assert!(known.translate(3).is_empty());
    }

    #[test]
    fn digits_are_bytes() {
        assert_eq!(bytes("00ff7A"), Some(vec![0, 255, 0x7a]));
        assert_eq!(bytes("0"), None);
        assert_eq!(bytes("0g"), None);
    }
}
