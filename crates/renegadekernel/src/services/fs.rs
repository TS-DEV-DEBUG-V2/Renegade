// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/fs.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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

//! `fsp-srv`: the SD card, which is a folder on the host. Guest paths cannot leave it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use renegadecpu::mem::Memory;
use renegadeloader::data::Data;

use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use super::saves::List;
use super::files::{Ahead, Kind};
use super::Simple;
use crate::svc::result;
use crate::Process;

const PARTITION_NOT_FOUND: u32 = 2 | 1001 << 9;
const PATH_NOT_FOUND: u32 = 2 | 1 << 9;
const ALREADY_EXISTS: u32 = 2 | 2 << 9;
const NO_DATA: u32 = 2 | 1002 << 9;
const NO_SD_CARD: u32 = 2 | 2001 << 9;
const HOST_ERROR: u32 = 2 | 5000 << 9;
const INVALID_PATH: u32 = 2 | 6002 << 9;
const OUT_OF_RANGE: u32 = 2 | 3005 << 9;

const MODE_WRITE: u32 = 2;
const LIST_FOLDERS: u32 = 1;
const LIST_FILES: u32 = 2;
const PATH_SIZE: usize = 0x301;
const ENTRY_SIZE: usize = 0x310;
const FREE_SPACE: u64 = 16 << 30;
/// A single transfer. Larger requests are cut short, which clients expect.
const MAX_TRANSFER: u64 = 64 << 20;

fn host(error: io::Error) -> u32 {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => PATH_NOT_FOUND,
        io::ErrorKind::AlreadyExists => ALREADY_EXISTS,
        _ => HOST_ERROR,
    }
}

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // Who asks, room for saves, and notes about files that were used.
        1 | 21..=25 | 27 | 28 | 32 | 35 | 1003 | 1004 | 1006 | 1016 => {}
        // The space for a cache, and for what comes with it.
        34 => reply.u64(FREE_SPACE),
        400 => reply.service(Simple { name: "device operator", run: devices }),
        500 | 501 => reply.service(Simple { name: "card notifier", run: |p, request, reply| {
            if request.command != 0 {
                return Err(UNKNOWN_COMMAND);
            }
            let event = p.new_event(false);
            reply.copy(event);
            Ok(())
        } }),
        1011 => {
            reply.u32(0);
            reply.u32(1);
        }
        // Partitions of the built-in storage, which belong to system software that Renegade does not have.
        11 | 12 => return Err(PARTITION_NOT_FOUND),
        18 => reply.service(FileSystem { root: p.system.sd.clone().ok_or(NO_SD_CARD)? }),
        // What the program itself saved, for each user.
        51 | 53 => {
            let folder = p.system.saves.clone().ok_or(NO_DATA)?;
            // The kind and number come after the program, the user and the number of a system save.
            let (kind, index) = (request.u32(0x28) as u8, request.u32(0x28) >> 16);
            let folder = match kind {
                NEWS => return Err(NO_DATA),
                DEVICE => beside(folder, "device"),
                TEMPORARY => beside(folder, "temporary"),
                CACHE => beside(folder, &format!("cache {index}")),
                _ => p.system.users.saves(&folder, request.data.get(0x10..0x20)),
            };
            fs::create_dir_all(&folder).map_err(host)?;
            reply.service(FileSystem { root: folder });
        }
        // The program's own data, also under its number, and with an update applied.
        200 | 201 | 203 => {
            if request.command == 201 && request.u64(0) != p.program_id {
                return Err(NO_DATA);
            }
            reply.service(Storage { data: p.system.data.clone().ok_or(NO_DATA)? });
        }
        // Add-ons, or data of the system.
        202 => {
            let id = request.u64(8);
            let known = p.system.add_ons.get(&id).cloned().or_else(|| super::archives::archive(id));
            let data = known.ok_or_else(|| {
                renegadelog::warn!(Files, "The program wants the data {id:016x}, which is not here");
                NO_DATA
            })?;
            reply.service(Storage { data });
        }
        // One program of several in a title. Only the first is here.
        205 if request.u32(0) as u8 == 0 => reply.service(Storage { data: p.system.data.clone().ok_or(NO_DATA)? }),
        205 => return Err(NO_DATA),
        60 | 61 | 64..=66 | 68 => reply.service(List::new(p)),
        62 => reply.service(List::new(p).only(CACHE)),
        1005 => reply.u32(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Kinds of saves apart from those of a user.
const NEWS: u8 = 2;
pub(super) const DEVICE: u8 = 3;
const TEMPORARY: u8 = 4;
pub(super) const CACHE: u8 = 5;

/// A folder next to another one.
pub(super) fn beside(folder: PathBuf, what: &str) -> PathBuf {
    let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    folder.with_file_name(format!("{name} {what}"))
}

fn devices(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // Whether there is an SD card and a game card.
        0 => reply.u8(p.system.sd.is_some() as u8),
        200 => reply.u8(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

struct FileSystem {
    root: PathBuf,
}

/// Joins a guest path to the root. Anything that could mean something else to the host is refused.
fn inside(root: &Path, guest: &str) -> Result<PathBuf, u32> {
    let mut path = root.to_path_buf();
    for part in guest.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." || part.contains(['\\', ':']) {
            return Err(INVALID_PATH);
        }
        path.push(part);
    }
    Ok(path)
}

impl FileSystem {
    fn path(&self, p: &Process, request: &Request, i: usize) -> Result<PathBuf, u32> {
        let (at, size) = request.input(i);
        let mut bytes = vec![0; (size as usize).min(PATH_SIZE)];
        p.mem.read_bytes(at, &mut bytes).map_err(|_| result::INVALID_ADDRESS)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        inside(&self.root, std::str::from_utf8(&bytes[..end]).map_err(|_| INVALID_PATH)?)
    }
}

impl Service for FileSystem {
    fn name(&self) -> &'static str {
        "file system"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        if matches!(request.command, 10..=12) {
            if request.command != 10 {
                reply.u64(FREE_SPACE);
            }
            return Ok(());
        }
        let path = self.path(p, request, 0)?;
        if matches!(request.command, 1 | 3 | 4 | 5 | 6 | 13) && path == self.root {
            // The card itself stays.
            return Err(INVALID_PATH);
        }
        if matches!(request.command, 0..=6 | 13) {
            p.system.files.forget();
        } else if path != self.root && p.system.files.kind(&path) == Kind::Missing {
            // Programs ask for many files that are not there.
            return Err(PATH_NOT_FOUND);
        }
        let name = path.strip_prefix(&self.root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        match request.command {
            0 => {
                renegadelog::info!(Files, "Creating \"{name}\"");
                let file = File::create_new(path).map_err(host)?;
                file.set_len(request.u64(8)).map_err(host)?;
            }
            1 => {
                renegadelog::info!(Files, "Deleting \"{name}\"");
                fs::remove_file(path).map_err(host)?;
            }
            2 => {
                fs::create_dir(path).map_err(host)?;
                renegadelog::info!(Files, "New folder \"{name}\"");
            }
            3 => fs::remove_dir(path).map_err(host)?,
            4 => fs::remove_dir_all(path).map_err(host)?,
            5 | 6 => {
                let to = self.path(p, request, 1)?;
                if to.exists() {
                    return Err(ALREADY_EXISTS);
                }
                fs::rename(path, to).map_err(host)?;
            }
            7 => reply.u32(match p.system.files.kind(&path) {
                Kind::File => 1,
                Kind::Folder => 0,
                _ => fs::metadata(path).map_err(host)?.is_file() as u32,
            }),
            8 => {
                let write = request.u32(0) & MODE_WRITE != 0;
                if p.system.files.kind(&path) == Kind::Folder {
                    return Err(PATH_NOT_FOUND);
                }
                let file = OpenOptions::new().read(true).write(write).open(path).map_err(host)?;
                let info = file.metadata().map_err(host)?;
                if !info.is_file() {
                    return Err(PATH_NOT_FOUND);
                }
                let how = if write { "for writing" } else { "for reading" };
                renegadelog::once!(Info, Files, "Opened \"{name}\" {how}, {} KB", info.len().div_ceil(1024));
                reply.service(OpenFile { file, ahead: (!write).then(Ahead::default) });
            }
            9 => {
                renegadelog::once!(Info, Files, "Listing \"/{name}\"");
                reply.service(Folder { entries: list(&path, request.u32(0))?, next: 0 })
            }
            14 => {
                let info = fs::metadata(path).map_err(host)?;
                for time in [info.created(), info.modified(), info.accessed()] {
                    let seconds = time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                    reply.u64(seconds);
                }
                reply.u64(1);
            }
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

fn list(path: &Path, wanted: u32) -> Result<Vec<[u8; ENTRY_SIZE]>, u32> {
    let mut found = Vec::new();
    for entry in fs::read_dir(path).map_err(host)? {
        let entry = entry.map_err(host)?;
        let Ok(info) = entry.metadata() else { continue };
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| n.len() < PATH_SIZE) else { continue };
        if wanted & if info.is_file() { LIST_FILES } else { LIST_FOLDERS } == 0 {
            continue;
        }
        let mut out = [0; ENTRY_SIZE];
        out[..name.len()].copy_from_slice(name.as_bytes());
        out[0x304] = info.is_file() as u8;
        out[0x308..].copy_from_slice(&info.len().to_le_bytes());
        found.push(out);
    }
    found.sort();
    Ok(found)
}

struct Folder {
    entries: Vec<[u8; ENTRY_SIZE]>,
    next: usize,
}

impl Service for Folder {
    fn name(&self) -> &'static str {
        "folder"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            0 => {
                let (at, size) = request.output(0);
                let count = (size as usize / ENTRY_SIZE).min(self.entries.len() - self.next);
                let entries = self.entries[self.next..self.next + count].concat();
                p.mem.write_bytes(at, &entries).map_err(|_| result::INVALID_ADDRESS)?;
                self.next += count;
                reply.u64(count as u64);
            }
            1 => reply.u64(self.entries.len() as u64),
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

/// The data that came with the program.
struct Storage {
    data: Arc<Data>,
}

/// Copies data of the game to guest memory. Clients are not told how much was read, so it has to be everything.
fn fetch(data: &Data, mem: &Memory, mut from: u64, mut at: u64, mut left: u64) {
    const STEP: u64 = 1 << 20;
    let mut piece = vec![0; left.min(STEP) as usize];
    while left > 0 {
        let piece = &mut piece[..left.min(STEP) as usize];
        if let Err(error) = data.read(from, piece) {
            renegadelog::error!(Files, "The game's data cannot be read: {error}");
            return;
        }
        if mem.write_bytes(at, piece).is_err() {
            return;
        }
        let size = piece.len() as u64;
        (from, at, left) = (from + size, at + size, left - size);
    }
}

impl Service for Storage {
    fn name(&self) -> &'static str {
        "storage"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            0 => {
                let (from, (at, space)) = (request.u64(0), request.output(0));
                let size = request.u64(8).min(space);
                if from.checked_add(size).is_none_or(|end| end > self.data.size()) {
                    return Err(OUT_OF_RANGE);
                }
                // Film players do this at the end of a file, without a place to read to.
                if size == 0 {
                    return Ok(());
                }
                let last = at.checked_add(size - 1).ok_or(result::INVALID_ADDRESS)?;
                for place in [at, last] {
                    p.mem.read::<1>(place).map_err(|_| {
                        renegadelog::warn!(Files, "Cannot read {size:#x} bytes at {from:#x} to {at:#x}");
                        result::INVALID_ADDRESS
                    })?;
                }
                // The other cores do not have to wait for the disk.
                let (data, mem) = (self.data.clone(), p.mem.clone());
                p.errand = Some(Box::new(move || fetch(&data, &mem, from, at, size)));
            }
            2 => {}
            4 => reply.u64(self.data.size()),
            // Hints about what will be read, and questions about the cache.
            5 => reply.bytes(&[0; 0x40]),
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

struct OpenFile {
    file: File,
    /// For files that nobody can write to while they are open.
    ahead: Option<Ahead>,
}

impl Service for OpenFile {
    fn name(&self) -> &'static str {
        "file"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        let (offset, size) = (request.u64(8), request.u64(16).min(MAX_TRANSFER));
        if offset > i64::MAX as u64 {
            return Err(OUT_OF_RANGE);
        }
        match request.command {
            0 => {
                let (at, space) = request.output(0);
                let mut once = Ahead::default();
                let data = self.ahead.as_mut().unwrap_or(&mut once).read(&self.file, offset, size.min(space) as usize).map_err(host)?;
                p.mem.write_bytes(at, data).map_err(|_| result::INVALID_ADDRESS)?;
                reply.u64(data.len() as u64);
            }
            1 => {
                let (at, available) = request.input(0);
                let mut data = vec![0; size.min(available) as usize];
                p.mem.read_bytes(at, &mut data).map_err(|_| result::INVALID_ADDRESS)?;
                self.file.seek(SeekFrom::Start(offset)).map_err(host)?;
                self.file.write_all(&data).map_err(host)?;
            }
            2 => self.file.flush().map_err(host)?,
            3 => self.file.set_len(request.u64(0)).map_err(host)?,
            4 => reply.u64(self.file.metadata().map_err(host)?.len()),
            5 => reply.bytes(&[0; 0x40]),
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_on_the_card() {
        let root = Path::new("card");
        assert_eq!(inside(root, "/switch/./a.nro"), Ok(root.join("switch").join("a.nro")));
        assert_eq!(inside(root, "/"), Ok(root.to_path_buf()));
        for bad in ["/../x", "/a/../../x", "/C:/x", "/a\\..\\..\\x"] {
            assert_eq!(inside(root, bad), Err(INVALID_PATH), "{bad}");
        }
    }
}
