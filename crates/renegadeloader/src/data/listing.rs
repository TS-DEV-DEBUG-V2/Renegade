// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/data/listing.rs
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

//! What is in data that is already one file: the names of all files and where they are. Input is untrusted, so every offset
//! is checked, and entries that go in circles end the search.

use std::io;

use super::{Data, HEADER_SIZE, NOTHING};

/// A file inside of the data.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Inside {
    /// Folders and name, with `/` between them.
    pub path: String,
    /// From where the files start.
    pub at: u64,
    pub size: u64,
}

struct Entries(Vec<u8>);

impl Entries {
    fn word(&self, at: usize) -> io::Result<u32> {
        let bytes = at.checked_add(4).and_then(|end| self.0.get(at..end)).ok_or(io::ErrorKind::InvalidData)?;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn long(&self, at: usize) -> io::Result<u64> {
        Ok(self.word(at)? as u64 | (self.word(at + 4)? as u64) << 32)
    }

    /// The name, whose length is at `at`.
    fn name(&self, at: usize) -> io::Result<String> {
        let size = self.word(at)? as usize;
        let bytes = (at + 4).checked_add(size).and_then(|end| self.0.get(at + 4..end)).ok_or(io::ErrorKind::InvalidData)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

impl Data {
    /// Where the files start, and all of them.
    pub fn listing(&self) -> io::Result<(u64, Vec<Inside>)> {
        /// More than any game has.
        const MOST_TABLE: u64 = 1 << 28;
        let mut header = vec![0; HEADER_SIZE as usize];
        self.read(0, &mut header)?;
        let header = Entries(header);
        let table = |at: usize| {
            let (start, size) = (header.long(at)?, header.long(at + 8)?);
            if size > MOST_TABLE {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            let mut out = vec![0; size as usize];
            self.read(start, &mut out)?;
            Ok(Entries(out))
        };
        let (folders, files, start) = (table(0x18)?, table(0x38)?, header.long(0x48)?);
        let mut found = Vec::new();
        // Each entry has at least this size, so there cannot be more of them.
        let mut left = (folders.0.len() + files.0.len()) / 0x18 + 1;
        let mut open = vec![(0u32, String::new())];
        while let Some((folder, path)) = open.pop() {
            let at = folder as usize;
            let mut next = |which: u32| {
                left = left.checked_sub((which != NOTHING) as usize).ok_or(io::ErrorKind::InvalidData)?;
                Ok::<_, io::Error>((which != NOTHING).then_some(which))
            };
            let mut file = next(folders.word(at + 12)?)?;
            while let Some(at) = file {
                let at = at as usize;
                let (from, size) = (files.long(at + 8)?, files.long(at + 16)?);
                found.push(Inside { path: format!("{path}{}", files.name(at + 28)?), at: from, size });
                file = next(files.word(at + 4)?)?;
            }
            let mut inner = next(folders.word(at + 8)?)?;
            while let Some(at) = inner {
                open.push((at, format!("{path}{}/", folders.name(at as usize + 20)?)));
                inner = next(folders.word(at as usize + 4)?)?;
            }
        }
        Ok((start, found))
    }
}
