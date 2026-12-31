// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/compiled.rs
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

//! What the compilers of DirectX 12 made of shaders. They take up to seconds for one, and keep nothing on their own. Drivers do
//! that for the step after it. The file has one entry after the other, and only grows.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

const MAGIC: &[u8; 8] = b"RNGDDXC1";
/// Two hashes of the source, the size of the code and its hash.
const HEADER: usize = 32;

type Key = [u64; 2];

pub(super) struct Compiled {
    path: PathBuf,
    /// Which compiler is used. Others make other code.
    compiler: u64,
    /// Read when the first shader is asked for, which never happens with Vulkan.
    all: OnceLock<Mutex<All>>,
}

struct All {
    known: HashMap<Key, Box<[u8]>>,
    /// `None` if it cannot be written.
    file: Option<File>,
}

/// Entries of a file, and how long the part is that is right.
fn read(data: &[u8]) -> (HashMap<Key, Box<[u8]>>, usize) {
    let mut known = HashMap::new();
    if data.get(..8) != Some(MAGIC) {
        return (known, 0);
    }
    let mut at = 8;
    while let Some(header) = data.get(at..at + HEADER) {
        let word = |i: usize| u64::from_le_bytes(header[i * 8..i * 8 + 8].try_into().unwrap());
        let start = at + HEADER;
        let end = usize::try_from(word(2)).ok().and_then(|size| start.checked_add(size));
        let Some(code) = end.and_then(|end| data.get(start..end)).filter(|c| renegademaxwell::fingerprint(c) == word(3)) else { break };
        known.insert([word(0), word(1)], code.into());
        at = start + code.len();
    }
    (known, at)
}

impl All {
    fn open(path: &Path) -> All {
        let (known, right) = read(&std::fs::read(path).unwrap_or_default());
        let open = || -> std::io::Result<File> {
            let mut file = OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
            // What was written last can be incomplete.
            file.set_len(right as u64)?;
            file.seek(SeekFrom::End(0))?;
            if right == 0 {
                file.write_all(MAGIC)?;
            }
            Ok(file)
        };
        let file = open().inspect_err(|e| renegadelog::warn!(Gpu, "Compiled shaders cannot be kept: {e}")).ok();
        All { known, file }
    }
}

impl Compiled {
    pub fn new(path: PathBuf, compiler: u64) -> Compiled {
        Compiled { path, compiler, all: OnceLock::new() }
    }

    fn key(&self, source: &str, entry: &str, stage: &str) -> Key {
        let mut hasher = DefaultHasher::new();
        (self.compiler, source.len(), entry, stage, source).hash(&mut hasher);
        [renegademaxwell::fingerprint(source.as_bytes()), hasher.finish()]
    }

    fn with<T>(&self, work: impl FnOnce(&mut All) -> T) -> T {
        let all = self.all.get_or_init(|| Mutex::new(All::open(&self.path)));
        work(&mut all.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn find(&self, source: &str, entry: &str, stage: &str) -> Option<Vec<u8>> {
        let key = self.key(source, entry, stage);
        self.with(|all| all.known.get(&key).map(|code| code.to_vec()))
    }

    pub fn keep(&self, source: &str, entry: &str, stage: &str, code: &[u8]) {
        let key = self.key(source, entry, stage);
        let words = [key[0], key[1], code.len() as u64, renegademaxwell::fingerprint(code)];
        let entry: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).chain(code.iter().copied()).collect();
        self.with(|all| {
            if all.known.insert(key, code.into()).is_some() {
                return;
            }
            if all.file.as_mut().is_some_and(|file| file.write_all(&entry).is_err()) {
                all.file = None;
            }
        });
    }
}

#[cfg(windows)]
impl wgpu::hal::dx12::Kept for Compiled {
    fn get(&self, source: &str, entry: &str, stage: &str) -> Option<Vec<u8>> {
        self.find(source, entry, stage)
    }

    fn add(&self, source: &str, entry: &str, stage: &str, code: &[u8]) {
        self.keep(source, entry, stage, code);
    }
}

/// Keeps all shaders in this file from now on.
pub(super) fn keep_in(file: PathBuf) {
    #[cfg(windows)]
    wgpu::hal::dx12::keep_shaders(Some(std::sync::Arc::new(Compiled::new(file, crate::compilers::number()))));
    #[cfg(not(windows))]
    let _ = file;
}

#[test]
fn shaders_are_kept_and_found_again() {
    let file = std::env::temp_dir().join(format!("renegade-compiled-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let first = Compiled::new(file.clone(), 1);
    assert_eq!(first.find("a", "main", "ps_6_0"), None);
    first.keep("a", "main", "ps_6_0", b"code of a");
    first.keep("b", "main", "ps_6_0", b"code of b, which is longer");
    assert_eq!(first.find("a", "main", "ps_6_0").as_deref(), Some(&b"code of a"[..]));
    drop(first);
    // The computer went off while the last one was written.
    let all = std::fs::read(&file).unwrap();
    std::fs::write(&file, &all[..all.len() - 3]).unwrap();
    let again = Compiled::new(file.clone(), 1);
    assert_eq!(again.find("a", "main", "ps_6_0").as_deref(), Some(&b"code of a"[..]));
    assert_eq!(again.find("b", "main", "ps_6_0"), None);
    assert_eq!(again.find("a", "main", "vs_6_0"), None);
    again.keep("c", "main", "ps_6_0", b"code of c");
    drop(again);
    assert_eq!(Compiled::new(file.clone(), 1).find("c", "main", "ps_6_0").as_deref(), Some(&b"code of c"[..]));
    assert_eq!(Compiled::new(file.clone(), 2).find("c", "main", "ps_6_0"), None);
    std::fs::remove_file(&file).unwrap();
}
