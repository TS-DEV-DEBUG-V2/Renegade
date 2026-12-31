// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/imports/pack.rs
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

//! Putting a save into a ZIP file, to keep it elsewhere or to give it to somebody.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

use crate::backups;

/// Archives have times of the last century's kind. The first possible one is as good as any.
const DATE: u16 = 1 << 5 | 1;

struct Entry {
    name: String,
    /// Checksum, packed size and size.
    about: [u32; 3],
    start: u32,
}

impl Entry {
    /// What is the same before the data and in the list at the end.
    fn header(&self) -> Vec<u8> {
        const VERSION: u16 = 20;
        const UTF_8: u16 = 1 << 11;
        const DEFLATE: u16 = 8;
        let mut out: Vec<u8> = [VERSION, UTF_8, DEFLATE, 0, DATE].iter().flat_map(|v| v.to_le_bytes()).collect();
        out.extend(self.about.iter().flat_map(|v| v.to_le_bytes()));
        out.extend((self.name.len() as u16).to_le_bytes());
        out.extend([0, 0]);
        out
    }
}

/// Packs a folder. The file only gets its name once it is complete.
pub fn pack(folder: &Path, to: &Path) -> io::Result<()> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for path in backups::list(folder)? {
        let data = fs::read(folder.join(&path))?;
        let mut sum = Crc::new();
        sum.update(&data);
        let mut packer = DeflateEncoder::new(Vec::new(), Compression::default());
        packer.write_all(&data)?;
        let packed = packer.finish()?;
        let name = path.to_string_lossy().replace('\\', "/");
        let size = |n: usize| u32::try_from(n).map_err(|_| io::Error::other("the save is too large for a ZIP file"));
        let entry = Entry { name, about: [sum.sum(), size(packed.len())?, size(data.len())?], start: size(out.len())? };
        out.extend(b"PK\x03\x04");
        out.extend(entry.header());
        out.extend(entry.name.as_bytes());
        out.extend(packed);
        list.push(entry);
    }
    if list.is_empty() {
        return Err(io::Error::other("there is no save yet"));
    }
    let start = out.len() as u32;
    for entry in &list {
        out.extend(b"PK\x01\x02\x14\x00");
        out.extend(entry.header());
        // No note, one archive, and nothing special about the file.
        out.extend([0; 10]);
        out.extend(entry.start.to_le_bytes());
        out.extend(entry.name.as_bytes());
    }
    let (size, count) = (out.len() as u32 - start, (list.len() as u16).to_le_bytes());
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([count, count].concat());
    out.extend([size.to_le_bytes(), start.to_le_bytes()].concat());
    out.extend([0, 0]);
    let part = to.with_extension("part");
    fs::write(&part, out)?;
    fs::rename(part, to)
}
