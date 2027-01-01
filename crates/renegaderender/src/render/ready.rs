// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/ready.rs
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


//! Finished code of shaders, as the host's driver takes it. Without it every start has to read the text of each program
//! again, which takes several times as long as everything else once the driver has its own cache. With thousands of shaders
//! that is most of the time until a game begins.
//!
//! The file starts with a number for everything that changes the code besides the text. Then there is one entry after the
//! other, which stay in the file until they are needed.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use renegademaxwell::shader::Program;

const MAGIC: &[u8; 8] = b"RNGDRDY1";
/// After this and the number of the host the entries begin.
const START: u64 = 16;
/// Two hashes of the text, the size of the rest, and its hash.
const HEADER: usize = 32;
/// Goes up when something else than the text changes what comes out, like how the bindings are numbered.
const VERSION: u32 = 1;

type Key = [u64; 2];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Stage {
    Vertex,
    Fragment,
    Compute,
}

/// The code of each stage of a program.
pub(super) type Code = Vec<(Stage, Vec<u32>)>;

/// The graphics card, its driver and the way to it, and how files for it end.
static HOST: OnceLock<(u64, &str)> = OnceLock::new();

pub(super) fn set_host(host: &wgpu::AdapterInfo) {
    let mut hasher = DefaultHasher::new();
    format!("{host:?}").hash(&mut hasher);
    let ending = if host.backend == wgpu::Backend::Dx12 { ".ready-dx" } else { ".ready-vk" };
    let _ = HOST.set((hasher.finish(), ending));
}

struct Place {
    at: u64,
    size: usize,
    sum: u64,
}

struct Entries {
    file: File,
    known: HashMap<Key, Place>,
    end: u64,
}

pub(super) struct Ready(Mutex<Entries>);

fn key(program: &Program) -> Key {
    let mut hasher = DefaultHasher::new();
    program.wgsl.hash(&mut hasher);
    [renegademaxwell::fingerprint(program.wgsl.as_bytes()), hasher.finish()]
}

fn word(bytes: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap())
}

impl Entries {
    fn open(path: &Path, host: u64) -> io::Result<Entries> {
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        let length = file.metadata()?.len();
        let (mut known, mut end) = (HashMap::new(), START);
        let mut reader = BufReader::with_capacity(1 << 12, &file);
        let mut start = [0; START as usize];
        let is_ours = reader.read_exact(&mut start).is_ok() && start[..8] == *MAGIC && word(&start, 1) == host;
        let mut header = [0; HEADER];
        while is_ours && reader.read_exact(&mut header).is_ok() {
            let (at, size) = (end + HEADER as u64, word(&header, 2));
            let Some(next) = at.checked_add(size).filter(|&next| next <= length) else { break };
            reader.seek_relative(size as i64)?;
            known.insert([word(&header, 0), word(&header, 1)], Place { at, size: size as usize, sum: word(&header, 3) });
            end = next;
        }
        if !is_ours {
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&[&MAGIC[..], &host.to_le_bytes()].concat())?;
        }
        // What was written last can be incomplete.
        file.set_len(end)?;
        Ok(Entries { file, known, end })
    }

    fn read(&mut self, key: &Key) -> Option<Vec<u8>> {
        let place = self.known.get(key)?;
        let mut data = vec![0; place.size];
        let read = self.file.seek(SeekFrom::Start(place.at)).and_then(|_| self.file.read_exact(&mut data));
        (read.is_ok() && renegademaxwell::fingerprint(&data) == place.sum).then_some(data)
    }

    fn write(&mut self, key: Key, data: &[u8]) -> io::Result<()> {
        let sum = renegademaxwell::fingerprint(data);
        let entry: Vec<u8> =
            [key[0], key[1], data.len() as u64, sum].iter().flat_map(|w| w.to_le_bytes()).chain(data.iter().copied()).collect();
        self.file.seek(SeekFrom::Start(self.end))?;
        self.file.write_all(&entry)?;
        self.known.insert(key, Place { at: self.end + HEADER as u64, size: data.len(), sum });
        self.end += entry.len() as u64;
        Ok(())
    }
}

/// Each stage as its number, how many words it has, and these.
fn pack(code: &Code) -> Vec<u8> {
    let words = code.iter().flat_map(|(stage, words)| [*stage as u32, words.len() as u32].into_iter().chain(words.iter().copied()));
    words.flat_map(u32::to_le_bytes).collect()
}

fn unpack(data: &[u8]) -> Option<Code> {
    let words: Vec<u32> = data.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    let (mut rest, mut code) = (&words[..], Vec::new());
    while let [stage, size, more @ ..] = rest {
        let stage = [Stage::Vertex, Stage::Fragment, Stage::Compute].into_iter().find(|s| *s as u32 == *stage)?;
        let (own, after) = more.split_at_checked(*size as usize)?;
        code.push((stage, own.to_vec()));
        rest = after;
    }
    (!code.is_empty()).then_some(code)
}

impl Ready {
    /// `None` if the host takes no finished code, or the file cannot be used.
    pub fn open(device: &wgpu::Device, path: impl FnOnce(&str) -> PathBuf) -> Option<Ready> {
        let (host, ending) = HOST.get().filter(|_| device.features().contains(wgpu::Features::SPIRV_SHADER_PASSTHROUGH))?;
        let mut hasher = DefaultHasher::new();
        (host, VERSION, device.features().bits()).hash(&mut hasher);
        #[cfg(windows)]
        crate::compilers::number().hash(&mut hasher);
        format!("{:?}", device.limits()).hash(&mut hasher);
        let opened = Entries::open(&path(ending), hasher.finish());
        let opened = opened.inspect_err(|e| renegadelog::warn!(Gpu, "Finished shaders cannot be kept: {e}")).ok()?;
        renegadelog::debug!(Shader, "{} shaders are finished already", opened.known.len());
        Some(Ready(Mutex::new(opened)))
    }

    pub fn find(&self, program: &Program) -> Option<Code> {
        let key = key(program);
        let data = self.0.lock().unwrap_or_else(PoisonError::into_inner).read(&key)?;
        unpack(&data)
    }

    pub fn keep(&self, program: &Program, code: &Code) {
        let key = key(program);
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if code.is_empty() || all.known.contains_key(&key) {
            return;
        }
        if let Err(error) = all.write(key, &pack(code)) {
            renegadelog::once!(Warning, Gpu, "A finished shader cannot be kept: {error}");
        }
    }
}

/// What a pipeline is made of: the whole program for all stages, or one module for each.
pub(super) struct Modules(Vec<(Option<Stage>, wgpu::ShaderModule)>);

impl Modules {
    pub fn from_text(device: &wgpu::Device, program: &Program) -> Modules {
        let source = wgpu::ShaderSource::Wgsl(program.wgsl.as_str().into());
        Modules(vec![(None, device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("guest"), source }))])
    }

    pub fn from_code(device: &wgpu::Device, code: &Code) -> Modules {
        let make = |(stage, words): &(Stage, Vec<u32>)| {
            let source = words.as_slice().into();
            // SAFETY: wgpu made this from a program that it had checked, for the same card and driver, and the sum is right.
            let module =
                unsafe { device.create_shader_module_spirv(&wgpu::ShaderModuleDescriptorSpirV { label: Some("guest"), source }) };
            (Some(*stage), module)
        };
        Modules(code.iter().map(make).collect())
    }

    pub fn of(&self, stage: Stage) -> &wgpu::ShaderModule {
        &self.0.iter().find(|(s, _)| s.is_none_or(|s| s == stage)).unwrap_or(&self.0[0]).1
    }
}

/// Builds something from text, and returns the finished code of its shaders too.
pub(super) fn watch<T>(build: impl FnOnce() -> T) -> (T, Code) {
    use wgpu::naga::ShaderStage;
    wgpu::hal::ready::watch();
    let built = build();
    let code = wgpu::hal::ready::take().into_iter().map(|(stage, bytes)| {
        let stage = match stage {
            ShaderStage::Vertex => Stage::Vertex,
            ShaderStage::Fragment => Stage::Fragment,
            ShaderStage::Compute => Stage::Compute,
        };
        let whole = bytes.chunks_exact(4);
        // Both kinds of code consist of words.
        whole.remainder().is_empty().then(|| (stage, whole.map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()))
    });
    (built, code.collect::<Option<Code>>().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(text: &str) -> Program {
        Program { wgsl: text.into(), bindings: Vec::new(), attributes: Vec::new(), colors: 1, origin: None }
    }

    #[test]
    fn code_is_found_at_the_next_start() {
        let path = std::env::temp_dir().join(format!("renegade-ready-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let open = |host| Ready(Mutex::new(Entries::open(&path, host).unwrap()));
        let first = open(1);
        let code = vec![(Stage::Vertex, vec![1, 2, 3]), (Stage::Fragment, vec![4])];
        assert_eq!(first.find(&program("a")), None);
        first.keep(&program("a"), &code);
        first.keep(&program("b"), &vec![(Stage::Compute, vec![5; 2000])]);
        assert_eq!(first.find(&program("a")), Some(code.clone()));
        drop(first);
        // The computer went off while the last one was written.
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..whole.len() - 3]).unwrap();
        let again = open(1);
        assert_eq!((again.find(&program("a")), again.find(&program("b"))), (Some(code.clone()), None));
        again.keep(&program("c"), &code);
        drop(again);
        assert_eq!(open(1).find(&program("c")), Some(code));
        // A new driver.
        assert_eq!(open(2).find(&program("a")), None);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn damaged_code_is_not_used() {
        assert_eq!(unpack(&[0, 0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 0]), None);
        assert_eq!(unpack(&[7, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(unpack(&[]), None);
    }
}
