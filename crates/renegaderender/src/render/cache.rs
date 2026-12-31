// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/cache.rs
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

//! Keeps what pipelines are made of in a file, so that they can be built before a program needs them again.
//!
//! Each line is a program or a pipeline, and new ones only ever come at the end. If something stops in the middle, just
//! the last line is lost.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use renegademaxwell::shader::Program;
use serde::{Deserialize, Serialize};

use super::builder::{hash, Recipe};

#[derive(Serialize, Deserialize)]
enum Line<'a> {
    /// What translated the programs. Another version may do that differently.
    Translator(std::borrow::Cow<'a, str>),
    Program(std::borrow::Cow<'a, Program>),
    /// With the hash of its program, which came before.
    Pipeline(u64, std::borrow::Cow<'a, Recipe>),
}

/// Older translators that made exactly the same as the current one. This has to be empty again when it changes what it makes.
const SAME: &[&str] = &["732552ed3f8cc415"];

pub(super) struct Cache(Mutex<Writer>);

struct Writer {
    file: File,
    programs: HashSet<u64>,
    pipelines: HashSet<(u64, Recipe)>,
}

impl Cache {
    /// Also returns what is in it. No cache if the file cannot be used, which only costs time.
    pub fn open(path: &Path) -> (Option<Cache>, Vec<(Arc<Program>, Recipe)>) {
        Cache::try_open(path, renegademaxwell::shader::TRANSLATOR).unwrap_or_else(|error| {
            renegadelog::warn!(Gpu, "There is no shader cache, as {} cannot be used: {error}", path.display());
            (None, Vec::new())
        })
    }

    fn try_open(path: &Path, translator: &str) -> std::io::Result<(Option<Cache>, Vec<(Arc<Program>, Recipe)>)> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        let (mut programs, mut known) = (HashMap::new(), Vec::new());
        // Everything up to here can stay.
        let mut good = 0;
        for text in data.split_inclusive(|&b| b == b'\n') {
            let line = text.strip_suffix(b"\n").and_then(|t| serde_json::from_slice::<Line>(t).ok());
            match line {
                Some(Line::Translator(name)) if good == 0 && (name == translator || SAME.contains(&&*name)) => {}
                Some(Line::Program(program)) if good != 0 => {
                    programs.insert(hash(&program), Arc::new(program.into_owned()));
                }
                Some(Line::Pipeline(number, recipe)) if programs.contains_key(&number) => {
                    known.push((programs[&number].clone(), recipe.into_owned()));
                }
                _ => break,
            }
            good += text.len();
        }
        file.set_len(good as u64)?;
        file.seek(SeekFrom::End(0))?;
        let pipelines = known.iter().map(|(p, r)| (hash(p), r.clone())).collect();
        let mut writer = Writer { file, programs: programs.into_keys().collect(), pipelines };
        if good == 0 {
            writer.write(&Line::Translator(translator.into()))?;
        }
        Ok((Some(Cache(Mutex::new(writer))), known))
    }

    pub fn add(&self, number: u64, program: &Program, recipe: &Recipe) {
        use std::borrow::Cow::Borrowed;
        let mut writer = self.0.lock().unwrap();
        if !writer.pipelines.insert((number, recipe.clone())) {
            return;
        }
        let is_new = writer.programs.insert(number);
        let first = if is_new { writer.write(&Line::Program(Borrowed(program))) } else { Ok(()) };
        if let Err(error) = first.and_then(|()| writer.write(&Line::Pipeline(number, Borrowed(recipe)))) {
            renegadelog::debug!(Gpu, "A pipeline is not in the shader cache: {error}");
        }
    }
}

impl Writer {
    fn write(&mut self, line: &Line) -> std::io::Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        self.file.write_all(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_is_whole() {
        let path = std::env::temp_dir().join(format!("renegade-cache-{}", std::process::id()));
        let program = |wgsl: &str| Program { wgsl: wgsl.into(), bindings: Vec::new(), attributes: vec![2], colors: 1, origin: None };
        let open = |translator| {
            let (cache, known) = Cache::try_open(&path, translator).unwrap();
            (cache.unwrap(), known.into_iter().map(|(p, _)| p.wgsl.clone()).collect::<Vec<_>>())
        };
        let (cache, known) = open("1");
        assert!(known.is_empty());
        for wgsl in ["a", "b", "a"] {
            cache.add(hash(&program(wgsl)), &program(wgsl), &Recipe::Job);
        }
        drop(cache);
        assert_eq!(open("1").1, ["a", "b"]);
        // The last line was not written to its end.
        let length = std::fs::metadata(&path).unwrap().len();
        OpenOptions::new().write(true).open(&path).unwrap().set_len(length - 3).unwrap();
        let (cache, known) = open("1");
        assert_eq!(known, ["a"]);
        cache.add(hash(&program("c")), &program("c"), &Recipe::Job);
        drop(cache);
        assert_eq!(open("1").1, ["a", "c"]);
        // Another version translates differently.
        assert!(open("2").1.is_empty());
        assert!(open("2").1.is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
