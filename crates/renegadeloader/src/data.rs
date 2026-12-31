// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/data.rs
//   Part of: renegadeloader - opening homebrew and games that are already decrypted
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

//! Pieces of files on the host, and the data of a game (its RomFS) made of them.

mod habit;
mod listing;
mod made;
mod merged;
mod open;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use habit::Habit;
pub use merged::New;
use open::{read_exact_at, Open};

/// A part of a file, which is read only when it is needed.
#[derive(Clone)]
pub struct Piece {
    file: Arc<File>,
    start: u64,
    size: u64,
}

impl Piece {
    pub fn open(path: &Path) -> io::Result<Piece> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        Ok(Piece { file: Arc::new(file), start: 0, size })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// `None` if it does not lie inside of this one.
    pub fn part(&self, start: u64, size: u64) -> Option<Piece> {
        let inside = start.checked_add(size)? <= self.size;
        inside.then(|| Piece { file: self.file.clone(), start: self.start + start, size })
    }

    /// Fills `out`, or fails if there is less.
    pub fn read(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        if at.checked_add(out.len() as u64).is_none_or(|end| end > self.size) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        read_exact_at(&self.file, self.start + at, out)
    }

    pub fn bytes(&self, at: u64, size: u64) -> io::Result<Vec<u8>> {
        if at.checked_add(size).is_none_or(|end| end > self.size) {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let mut out = vec![0; size as usize];
        self.read(at, &mut out)?;
        Ok(out)
    }
}

enum Content {
    Bytes(Vec<u8>),
    Piece(Piece),
    /// Other data, from some place on.
    Data(Arc<Data>, u64),
    /// Opened when it is needed, as games can have more files than the host lets anyone keep open.
    File(PathBuf),
}

/// The data of a game as one long file, which is what games read.
pub struct Data {
    /// Where each part starts, its size, and what it is. In order, with zeros between them.
    parts: Vec<(u64, u64, Content)>,
    size: u64,
    open: Open,
    /// What the game reads, if that is remembered.
    habit: OnceLock<Habit>,
}

const HEADER_SIZE: u64 = 0x50;
const DATA_START: u64 = 0x200;
const NOTHING: u32 = u32::MAX;

/// Folders or files while their tables are made.
struct Table {
    buckets: Vec<u32>,
    entries: Vec<u8>,
}

impl Table {
    fn new(count: usize) -> Table {
        Table { buckets: vec![NOTHING; count.max(3) | 1], entries: Vec::new() }
    }

    /// Adds an entry, whose hash follows `fields`, and returns where it is.
    fn add(&mut self, parent: u32, fields: &[u32], name: &str) -> u32 {
        let at = self.entries.len() as u32;
        let hash = name.bytes().fold(parent ^ 123_456_789, |h, c| h.rotate_right(5) ^ c as u32);
        let count = self.buckets.len();
        let bucket = &mut self.buckets[hash as usize % count];
        for v in [parent].iter().chain(fields).chain(&[*bucket, name.len() as u32]) {
            self.entries.extend_from_slice(&v.to_le_bytes());
        }
        *bucket = at;
        self.entries.extend_from_slice(name.as_bytes());
        self.entries.resize(self.entries.len().next_multiple_of(4), 0);
        at
    }

    fn set(&mut self, entry: u32, field: usize, v: u32) {
        let at = entry as usize + field * 4;
        self.entries[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

struct Folder {
    path: PathBuf,
    name: String,
    parent: usize,
    files: Vec<(String, PathBuf, u64)>,
    folders: Vec<usize>,
}

/// All folders below one, each after the one that it is in.
fn list(root: &Path) -> io::Result<Vec<Folder>> {
    let folder = |path, name, parent| Folder { path, name, parent, files: Vec::new(), folders: Vec::new() };
    let mut found = vec![folder(root.to_path_buf(), String::new(), 0)];
    let mut at = 0;
    while at < found.len() {
        let mut entries = fs::read_dir(&found[at].path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().into_string().map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
            let info = entry.metadata()?;
            if info.is_dir() {
                let index = found.len();
                found[at].folders.push(index);
                found.push(folder(entry.path(), name, at));
            } else if info.is_file() {
                found[at].files.push((name, entry.path(), info.len()));
            }
        }
        at += 1;
    }
    Ok(found)
}

impl Data {
    fn of(parts: Vec<(u64, u64, Content)>, size: u64) -> Data {
        Data { parts, size, open: Open::default(), habit: OnceLock::new() }
    }

    /// Remembers in this file what the game reads, and fetches at once what it read the last time.
    pub fn remember(self: &Arc<Data>, file: &Path) {
        if self.habit.set(Habit::open(file, self.size)).is_ok() {
            habit::fetch(self);
        }
    }

    /// Data that is already one file.
    pub fn image(piece: Piece) -> Data {
        let size = piece.size();
        Data::of(vec![(0, size, Content::Piece(piece))], size)
    }

    /// Data that lies in several places, one after the other.
    pub fn joined(pieces: Vec<Piece>) -> Data {
        let mut size = 0;
        let place = |piece: Piece| {
            let at = size;
            size += piece.size();
            (at, piece.size(), Content::Piece(piece))
        };
        let parts = pieces.into_iter().map(place).collect();
        Data::of(parts, size)
    }

    /// Puts the files of a folder together the way that games expect.
    pub fn folder(root: &Path) -> io::Result<Data> {
        // Fields of the entries.
        const SIBLING: usize = 1;
        const FIRST_FOLDER: usize = 2;
        const FIRST_FILE: usize = 3;
        let found = list(root)?;
        let mut folders = Table::new(found.len());
        let mut files = Table::new(found.iter().map(|f| f.files.len()).sum());
        let mut parts = Vec::new();
        let mut end = 0u64;
        let mut places: Vec<u32> = Vec::new();
        for folder in &found {
            // The first one is its own parent.
            let parent = places.get(folder.parent).copied().unwrap_or(0);
            let place = folders.add(parent, &[NOTHING; 3], &folder.name);
            places.push(place);
            let mut last = None;
            for (name, path, size) in &folder.files {
                end = end.next_multiple_of(16);
                let fields = [NOTHING, end as u32, (end >> 32) as u32, *size as u32, (*size >> 32) as u32];
                let file = files.add(place, &fields, name);
                match last {
                    Some(last) => files.set(last, SIBLING, file),
                    None => folders.set(place, FIRST_FILE, file),
                }
                last = Some(file);
                if *size != 0 {
                    parts.push((DATA_START + end, *size, Content::File(path.clone())));
                }
                end += size;
            }
        }
        for (folder, &place) in found.iter().zip(&places) {
            for (i, &inner) in folder.folders.iter().enumerate() {
                match i.checked_sub(1) {
                    Some(before) => folders.set(places[folder.folders[before]], SIBLING, places[inner]),
                    None => folders.set(place, FIRST_FOLDER, places[inner]),
                }
            }
        }

        Ok(Data::finished(folders, files, parts, end))
    }

    /// Adds the header and the tables. The files end at `end`.
    fn finished(folders: Table, files: Table, mut parts: Vec<(u64, u64, Content)>, end: u64) -> Data {
        let tables_start = (DATA_START + end).next_multiple_of(16);
        let buckets = |t: &Table| t.buckets.iter().flat_map(|b| b.to_le_bytes()).collect::<Vec<u8>>();
        let mut tables = Vec::new();
        let mut header = vec![HEADER_SIZE];
        for table in [buckets(&folders), folders.entries, buckets(&files), files.entries] {
            header.extend([tables_start + tables.len() as u64, table.len() as u64]);
            tables.extend(table);
        }
        header.push(DATA_START);
        let header: Vec<u8> = header.iter().flat_map(|v| v.to_le_bytes()).collect();
        let size = tables_start + tables.len() as u64;
        parts.insert(0, (0, HEADER_SIZE, Content::Bytes(header)));
        parts.push((tables_start, tables.len() as u64, Content::Bytes(tables)));
        Data::of(parts, size)
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Fills `out`, or fails if there is less.
    pub fn read(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        let Some(habit) = self.habit.get() else { return self.read_parts(at, out) };
        habit.note(at, out.len());
        habit.begin();
        let done = self.read_parts(at, out);
        habit.end();
        done
    }

    fn read_parts(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        let end = at.checked_add(out.len() as u64).filter(|&e| e <= self.size).ok_or(io::ErrorKind::UnexpectedEof)?;
        out.fill(0);
        let first = self.parts.partition_point(|(start, size, _)| start + size <= at);
        for (start, size, content) in self.parts[first..].iter().take_while(|p| p.0 < end) {
            let (from, to) = (at.max(*start), end.min(start + size));
            let out = &mut out[(from - at) as usize..(to - at) as usize];
            let from = from - start;
            match content {
                Content::Bytes(bytes) => out.copy_from_slice(&bytes[from as usize..][..out.len()]),
                Content::Piece(piece) => piece.read(from, out)?,
                Content::Data(data, start) => data.read(start + from, out)?,
                Content::File(path) => read_exact_at(&*self.open.get(path)?, from, out)?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Finds a file as games do: through the hashes.
    fn find(data: &Data, path: &str) -> Option<Vec<u8>> {
        let bytes = |at: u64, size: u64| {
            let mut out = vec![0; size as usize];
            data.read(at, &mut out).unwrap();
            out
        };
        let long = |at: u64| u64::from_le_bytes(bytes(at, 8).try_into().unwrap());
        let word = |at: u64| u32::from_le_bytes(bytes(at, 4).try_into().unwrap());
        let look = |table: u64, fields: u64, parent: u32, name: &str| {
            let (buckets, size, entries) = (long(table), long(table + 8), long(table + 16));
            let hash = name.bytes().fold(parent ^ 123_456_789, |h, c| h.rotate_right(5) ^ c as u32);
            let mut at = word(buckets + (hash as u64 % (size / 4)) * 4);
            while at != NOTHING {
                let entry = entries + at as u64;
                let length = word(entry + fields * 4 + 4) as u64;
                if word(entry) == parent && bytes(entry + fields * 4 + 8, length) == name.as_bytes() {
                    return Some((at, entry));
                }
                at = word(entry + fields * 4);
            }
            None
        };
        let mut parts: Vec<&str> = path.split('/').collect();
        let file = parts.pop()?;
        let folder = parts.iter().try_fold(0, |at, name| Some(look(0x08, 4, at, name)?.0))?;
        let (_, entry) = look(0x28, 6, folder, file)?;
        Some(bytes(long(0x48) + long(entry + 8), long(entry + 16)))
    }

    #[test]
    fn made_files_are_found() {
        let files: Vec<_> = (0..20).map(|i| (format!("file {i}"), vec![i as u8; i * 9])).collect();
        let data = Data::made(files.clone());
        for (name, content) in files {
            assert_eq!(find(&data, &name), Some(content), "{name}");
        }
        assert_eq!(find(&data, "file 20"), None);
    }

    #[test]
    fn folders_become_one_file() {
        let root = std::env::temp_dir().join(format!("renegade-data-{}", std::process::id()));
        fs::create_dir_all(root.join("a/deep")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        let files = [("top.txt", 5), ("a/one.bin", 1000), ("a/deep/two.bin", 17), ("b/empty", 0), ("b/three", 40_000)];
        let content = |size: usize| (0..size).map(|i| (i * 7 + size) as u8).collect::<Vec<u8>>();
        for (name, size) in files {
            fs::write(root.join(name), content(size)).unwrap();
        }
        let data = Data::folder(&root).unwrap();
        for (name, size) in files {
            assert_eq!(find(&data, name), Some(content(size)), "{name}");
        }
        assert_eq!(find(&data, "a/two.bin"), None);
        // Reads across files, and past the end.
        let mut all = vec![0; data.size() as usize];
        data.read(0, &mut all).unwrap();
        let mut some = vec![0; 2000];
        data.read(0x1f0, &mut some).unwrap();
        assert!(some == all[0x1f0..][..2000]);
        assert!(data.read(data.size() - 1, &mut some).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
