// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/files.rs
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

//! What makes files of the host quick enough for programs that ask for the same ones over and over, or read them in tiny
//! pieces. Every question to the host takes a while, above all on Windows.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long an answer counts. The user can put files on the card at any time.
const FRESH: Duration = Duration::from_secs(2);
/// More folders than this are not remembered at once.
const MOST_FOLDERS: usize = 256;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    File,
    Folder,
    Missing,
    /// Only the host can tell.
    Unsure,
}

type Entries = HashMap<String, Kind>;

/// Remembers what is in the folders where programs look for files.
#[derive(Default)]
pub struct Known {
    folders: HashMap<PathBuf, (Instant, Entries)>,
}

/// The name as the host compares it.
fn same(name: &str) -> String {
    if cfg!(windows) { name.to_lowercase() } else { name.to_owned() }
}

impl Known {
    pub fn kind(&mut self, path: &Path) -> Kind {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
            return Kind::Unsure;
        };
        if self.folders.get(folder).is_none_or(|(when, _)| when.elapsed() > FRESH) {
            let Ok(entries) = entries(folder) else { return Kind::Unsure };
            if self.folders.len() >= MOST_FOLDERS {
                self.folders.clear();
            }
            self.folders.insert(folder.to_owned(), (Instant::now(), entries));
        }
        match self.folders[folder].1.get(&same(name)) {
            Some(&kind) => kind,
            // Windows has other names for the same file: short ones, and those that end with something it ignores.
            None if cfg!(windows) && (name.contains('~') || name.ends_with(['.', ' '])) => Kind::Unsure,
            None => Kind::Missing,
        }
    }

    /// Has to be called whenever the program makes, moves or deletes something.
    pub fn forget(&mut self) {
        self.folders.clear();
    }
}

/// A folder that is not there has nothing in it.
fn entries(folder: &Path) -> io::Result<Entries> {
    let list = match fs::read_dir(folder) {
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(Entries::new()),
        list => list?,
    };
    let mut entries = Entries::new();
    for entry in list {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let kind = match entry.file_type() {
            Ok(kind) if kind.is_file() => Kind::File,
            Ok(kind) if kind.is_dir() => Kind::Folder,
            _ => Kind::Unsure,
        };
        entries.insert(same(&name), kind);
    }
    Ok(entries)
}

/// Reads as much as there is, without moving anything else that reads the file.
pub fn read_at(file: &File, mut at: u64, mut into: &mut [u8]) -> io::Result<usize> {
    let mut count = 0;
    while !into.is_empty() {
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(file, into, at);
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(file, into, at);
        match read {
            Ok(0) => break,
            Ok(n) => {
                (count, at) = (count + n, at + n as u64);
                into = &mut into[n..];
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(count)
}

/// The next piece of a file that is read bit by bit.
#[derive(Default)]
pub struct Ahead {
    from: u64,
    data: Vec<u8>,
}

impl Ahead {
    const PIECE: usize = 64 << 10;

    /// Up to `size` bytes at `at`. Fewer only at the end of the file. Nobody may write to the file meanwhile.
    pub fn read(&mut self, file: &File, at: u64, size: usize) -> io::Result<&[u8]> {
        let has = |a: &Ahead| at >= a.from && at + size as u64 <= a.from + a.data.len() as u64;
        if !has(self) {
            // Whoever jumps around, or takes much at once, would only wait for bytes that nobody wants.
            let goes_on = at == 0 || at >= self.from && at <= self.from + self.data.len() as u64;
            let want = if goes_on { size.max(Ahead::PIECE) } else { size };
            // Programs may ask for far more than there is.
            let left = if want > Ahead::PIECE { file.metadata()?.len().saturating_sub(at) } else { u64::MAX };
            if self.data.capacity() > 16 * Ahead::PIECE {
                self.data = Vec::new();
            }
            self.data.resize(want.min(left as usize), 0);
            self.from = at;
            let read = read_at(file, at, &mut self.data);
            self.data.truncate(*read.as_ref().unwrap_or(&0));
            read?;
        }
        let start = (at - self.from) as usize;
        Ok(&self.data[start..self.data.len().min(start + size)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("renegade files {name} {}", std::process::id()));
        fs::create_dir_all(folder.join("Inner")).unwrap();
        folder
    }

    #[test]
    fn answers_are_those_of_the_host() {
        let folder = folder("known");
        fs::write(folder.join("Here.txt"), "a").unwrap();
        let mut known = Known::default();
        assert_eq!(known.kind(&folder.join("Here.txt")), Kind::File);
        assert_eq!(known.kind(&folder.join("Inner")), Kind::Folder);
        assert_eq!(known.kind(&folder.join("new")), Kind::Missing);
        assert_eq!(known.kind(&folder.join("no folder").join("new")), Kind::Missing);
        let other = if cfg!(windows) { Kind::File } else { Kind::Missing };
        assert_eq!(known.kind(&folder.join("HERE.TXT")), other);
        fs::write(folder.join("new"), "b").unwrap();
        known.forget();
        assert_eq!(known.kind(&folder.join("new")), Kind::File);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pieces_make_the_whole() {
        let folder = folder("ahead");
        let all: Vec<u8> = (0..200_000u32).map(|i| (i * 7 >> 3) as u8).collect();
        fs::write(folder.join("data"), &all).unwrap();
        let file = File::open(folder.join("data")).unwrap();
        let mut ahead = Ahead::default();
        for (at, size) in [(0, 10), (10, 500), (150_000, 70), (149_000, 1100), (199_990, 100), (200_000, 5), (300_000, 5), (0, 200_001)] {
            let right = &all[at.min(all.len())..(at + size).min(all.len())];
            assert!(ahead.read(&file, at as u64, size).unwrap() == right, "{size} at {at}");
        }
        let mut at = 0;
        while at < all.len() {
            let piece = ahead.read(&file, at as u64, 4096).unwrap();
            assert!(piece == &all[at..(at + 4096).min(all.len())]);
            at += piece.len();
        }
        drop(file);
        fs::remove_dir_all(folder).unwrap();
    }
}
