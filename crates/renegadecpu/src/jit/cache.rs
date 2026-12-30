// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/cache.rs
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

//! Keeps compiled code in files, so that a program does not have to be compiled again.
//!
//! Compiled code has no addresses of the host in it, only distances inside the arena. So all of it can be written as it
//! is and be read to another place. A file only counts for exactly the same guest code, JIT and kind of host.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::*;

const MAGIC: u64 = u64::from_le_bytes(*b"RENJIT01");
/// Magic, key, bytes of code, blocks, sites, slow paths, sum of the rest.
const HEADER: usize = 7 * 8;
const BLOCK: usize = 12;
const SITE: usize = 8;
const PATH: usize = 34;

pub struct Cache {
    folder: PathBuf,
    /// Names the guest code that the blocks belong to.
    key: Option<u64>,
    /// How many blocks came from the file.
    known: usize,
    /// How often it may still look for a file. Programs that keep changing their code gain nothing.
    tries: u32,
}

impl Jit {
    /// Keeps compiled code in this folder, which should be for one program only.
    pub fn set_cache(&mut self, folder: PathBuf) {
        self.shared.code().set_cache(folder);
    }

    /// Writes the code if much of it is new.
    pub fn save(&mut self, mem: &Memory) {
        // The guest code may have changed without anyone noticing, and then the file would be wrong for ever.
        if self.shared.fits(mem) {
            self.shared.code().save(mem);
        }
    }
}

impl Code {
    fn set_cache(&mut self, folder: PathBuf) {
        // What it counts is in the code, and has an address.
        if !cfg!(feature = "profile") {
            self.cache = Some(Cache { folder, key: None, known: 0, tries: 16 });
        }
    }

    /// Looks for code that fits what the guest has in memory now. Nothing may be compiled yet.
    pub(super) fn restore(&mut self, mem: &Memory) {
        let Some(cache) = &mut self.cache else { return };
        (cache.key, cache.known) = (None, 0);
        if cache.tries == 0 {
            return;
        }
        cache.tries -= 1;
        let start = Instant::now();
        let key = key(mem, self.features, self.direct);
        cache.key = Some(key);
        let path = cache.folder.join(name(key));
        match self.load(&path, key) {
            Ok(()) => {
                let count = self.blocks.len();
                self.cache.as_mut().unwrap().known = count;
                renegadelog::info!(Cpu, "Read {count} compiled blocks in {} ms", start.elapsed().as_millis());
            }
            Err(error) => {
                self.clear();
                if error.kind() != io::ErrorKind::NotFound {
                    renegadelog::debug!(Cpu, "Compiled code from earlier cannot be used: {error}");
                }
            }
        }
    }

    fn save(&mut self, mem: &Memory) {
        /// The whole file is written again, so a few more blocks have to wait for others.
        const WORTH: usize = 1000;
        const SHARE: usize = 16;
        let Some(cache) = &self.cache else { return };
        let (Some(key_then), new) = (cache.key, self.blocks.len().saturating_sub(cache.known)) else { return };
        if new < WORTH.max(cache.known / SHARE) || key(mem, self.features, self.direct) != key_then {
            return;
        }
        let start = Instant::now();
        let path = cache.folder.join(name(key_then));
        match self.store(&path, key_then) {
            Ok(()) => {
                let count = self.blocks.len();
                renegadelog::info!(Cpu, "Kept {count} compiled blocks in {} ms", start.elapsed().as_millis());
                self.cache.as_mut().unwrap().known = count;
                forget_old(path.parent().unwrap_or(Path::new(".")));
            }
            Err(error) => renegadelog::warn!(Cpu, "Compiled code cannot be kept: {error}"),
        }
    }

    fn load(&mut self, path: &Path, key: u64) -> io::Result<()> {
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        let mut header = [0; HEADER];
        file.read_exact(&mut header)?;
        let [magic, its_key, code, blocks, sites, paths, sum] =
            std::array::from_fn(|i| u64::from_le_bytes(header[i * 8..][..8].try_into().unwrap()));
        let rest = [(blocks, BLOCK), (sites, SITE), (paths, PATH)]
            .into_iter()
            .try_fold(0u64, |sum, (count, size)| sum.checked_add(count.checked_mul(size as u64)?))
            .ok_or_else(bad)?;
        let whole = rest.checked_add(code).and_then(|n| n.checked_add(HEADER as u64));
        if magic != MAGIC || its_key != key || whole != Some(length) {
            return Err(bad());
        }
        let base = self.arena.next();
        let place = self.arena.extend(code as usize).ok_or_else(bad)?;
        file.read_exact(place)?;
        let mut check = Sum::default();
        check.add(place);
        let mut tables = vec![0; rest as usize];
        file.read_exact(&mut tables)?;
        check.add(&tables);
        if check.0 != sum {
            return Err(bad());
        }
        let (block_data, tables) = tables.split_at(blocks as usize * BLOCK);
        let (site_data, path_data) = tables.split_at(sites as usize * SITE);
        let at = |data: &[u8]| base + u32::from_le_bytes(data[..4].try_into().unwrap()) as u64;
        let number = |data: &[u8]| u64::from_le_bytes(data[..8].try_into().unwrap());
        self.blocks = block_data.chunks_exact(BLOCK).map(|b| (number(b), at(&b[8..]))).collect();
        // SAFETY: nobody runs compiled code while it is read.
        let add_site = |site| unsafe { self.sites.push(site) };
        site_data.chunks_exact(SITE).map(|s| (at(s), at(&s[4..]))).for_each(add_site);
        let add_path = |path| unsafe { self.slow_paths.push(path) };
        path_data
            .chunks_exact(PATH)
            .map(|p| SlowPath {
                save: p[..9].try_into().unwrap(),
                reload: p[9..18].try_into().unwrap(),
                pc: number(&p[18..]),
                word: u32::from_le_bytes(p[26..30].try_into().unwrap()),
                resume: at(&p[30..]),
            })
            .for_each(add_path);
        Ok(())
    }

    fn store(&self, path: &Path, key: u64) -> io::Result<()> {
        let code = self.arena.after(self.fixed);
        let base = code.as_ptr() as u64;
        let at = |address: u64| ((address - base) as u32).to_le_bytes();
        let mut tables = Vec::new();
        for (pc, code) in &self.blocks {
            tables.extend_from_slice(&pc.to_le_bytes());
            tables.extend_from_slice(&at(*code));
        }
        for (access, slow) in self.sites.iter() {
            tables.extend_from_slice(&at(*access));
            tables.extend_from_slice(&at(*slow));
        }
        for path in self.slow_paths.iter() {
            tables.extend_from_slice(&path.save);
            tables.extend_from_slice(&path.reload);
            tables.extend_from_slice(&path.pc.to_le_bytes());
            tables.extend_from_slice(&path.word.to_le_bytes());
            tables.extend_from_slice(&at(path.resume));
        }
        let mut sum = Sum::default();
        sum.add(code);
        sum.add(&tables);
        let counts = [code.len(), self.blocks.len(), self.sites.len(), self.slow_paths.len()].map(|n| n as u64);
        let header: Vec<u8> =
            [MAGIC, key].into_iter().chain(counts).chain([sum.0]).flat_map(u64::to_le_bytes).collect();
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        // It only gets its name once it is complete.
        let part = path.with_extension("part");
        let mut file = File::create(&part)?;
        let (mut slowest, mut place, mut written) = (std::time::Duration::ZERO, 0, 0);
        for data in [&header[..], code, &tables].into_iter().flat_map(|d| d.chunks(PIECE)) {
            let start = Instant::now();
            file.write_all(data)?;
            written += data.len();
            if start.elapsed() > slowest {
                (slowest, place) = (start.elapsed(), written);
            }
        }
        renegadelog::debug!(Cpu, "Wrote {written} bytes, the slowest piece took {} ms at {place}", slowest.as_millis());
        drop(file);
        fs::rename(part, path)
    }
}

/// Bytes that are written at once.
const PIECE: usize = 4 << 20;

fn name(key: u64) -> String {
    format!("{key:016x}.code")
}

/// Keeps the newest file only, as every update of the program or of the JIT leaves an old one behind, and they are large.
fn forget_old(folder: &Path) {
    const KEEP: usize = 1;
    let files = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    let ours = files.filter(|p| p.extension().is_some_and(|e| e == "code" || e == "part"));
    let mut ours: Vec<_> = ours.filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p))).collect();
    ours.sort();
    for (_, path) in ours.iter().rev().skip(KEEP) {
        let _ = fs::remove_file(path);
    }
}

/// A name for everything that compiled code depends on.
fn key(mem: &Memory, features: vector::Features, direct: bool) -> u64 {
    let mut sum = Sum::default();
    let jit: u64 = env!("RENEGADE_JIT").parse().unwrap_or_default();
    // The compiler of this program places some fields as it likes.
    let layout = [emit::SPILL as u64, emit::JUMP_CACHE as u64, size_of::<Cpu>() as u64];
    for part in [jit, layout[0], layout[1], layout[2], features.number(), direct as u64] {
        sum.add(&part.to_le_bytes());
    }
    mem.each_code(|start, data| {
        sum.add(&start.to_le_bytes());
        sum.add(&(data.len() as u64).to_le_bytes());
        sum.add(data);
    });
    sum.0
}

/// Quick to work out for much data. It finds mistakes, not attacks.
#[derive(Default)]
struct Sum(u64);

impl Sum {
    fn add(&mut self, data: &[u8]) {
        const FACTOR: u64 = 0x9e37_79b9_7f4a_7c15;
        let mix = |lane: u64, v: u64| (lane ^ v).wrapping_mul(FACTOR).rotate_left(29);
        let mut lanes = [self.0, !self.0, data.len() as u64, FACTOR];
        let mut chunks = data.chunks_exact(32);
        for chunk in &mut chunks {
            for (lane, v) in lanes.iter_mut().zip(chunk.chunks_exact(8)) {
                *lane = mix(*lane, u64::from_le_bytes(v.try_into().unwrap()));
            }
        }
        for &byte in chunks.remainder() {
            lanes[0] = mix(lanes[0], byte as u64);
        }
        self.0 = lanes.into_iter().fold(self.0, mix);
        self.0 ^= self.0 >> 31;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Perm;

    const CODE: u64 = 0x71_0000_0000;
    const DATA: u64 = 0x10_0000;

    fn machine() -> (Cpu, Memory) {
        let code = include_bytes!("../../tests/guest/integer.bin");
        let mem = Memory::new();
        mem.map(CODE, (code.len() as u64).next_multiple_of(0x1000), Perm::RX, 0).unwrap();
        mem.write_forced(CODE, code).unwrap();
        mem.map(DATA, 0x4000, Perm::RW, 0).unwrap();
        let mut cpu = Cpu::new(|| 0);
        cpu.pc = CODE;
        cpu.x[28] = DATA;
        (cpu, mem)
    }

    /// Runs the program, which checks itself.
    fn run(jit: &mut Jit) -> Memory {
        let (mut cpu, mem) = machine();
        assert_eq!(jit.run(&mut cpu, &mem, 1_000_000), Some(Stop::Svc(0)));
        assert_eq!(cpu.x[0], 0);
        mem
    }

    #[test]
    fn code_runs_at_another_address() {
        let folder = std::env::temp_dir().join(format!("renegade-code-{}", std::process::id()));
        let path = folder.join("a.code");
        // Both exist at once, so that they cannot be at the same address.
        let (mut first, mut second, mut third) = (Jit::new().unwrap(), Jit::new().unwrap(), Jit::new().unwrap());
        let mem = run(&mut first);
        let first = first.shared.code();
        let key_now = key(&mem, first.features, first.direct);
        first.store(&path, key_now).unwrap();
        fs::rename(&path, folder.join(name(key_now))).unwrap();

        second.set_cache(folder.clone());
        run(&mut second);
        let second = second.shared.code();
        assert_eq!(second.cache.as_ref().unwrap().known, first.blocks.len());
        assert_eq!(second.blocks.len(), first.blocks.len(), "nothing had to be compiled");

        // A damaged file does not count.
        let path = folder.join(name(key_now));
        let mut data = fs::read(&path).unwrap();
        let middle = data.len() / 2;
        data[middle] ^= 1;
        fs::write(&path, &data).unwrap();
        third.set_cache(folder.clone());
        run(&mut third);
        let third = third.shared.code();
        assert_eq!(third.cache.as_ref().unwrap().known, 0);
        assert_eq!(third.blocks.len(), first.blocks.len());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_key_names_the_code() {
        let (_, mem) = machine();
        let features = vector::Features::detect();
        let before = key(&mem, features, true);
        assert_eq!(before, key(&machine().1, features, true));
        assert_ne!(before, key(&mem, features, false));
        mem.write_forced(CODE + 4, &[0x55]).unwrap();
        assert_ne!(before, key(&mem, features, true));
    }
}
