// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lossless/library.rs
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

//! Finds the compiled shaders in a user's own `Lossless.dll`. The file is only read: none of its code runs, and nothing of it
//! is kept. Everything in it is checked, as it could be any file.

use std::collections::HashMap;

/// The shaders by their number: the instructions of each.
pub struct Library(HashMap<u32, Vec<u32>>);

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn half(&self, at: usize) -> Option<usize> {
        Some(u16::from_le_bytes(self.0.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize)
    }

    fn word(&self, at: usize) -> Option<usize> {
        Some(u32::from_le_bytes(self.0.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
    }
}

/// Resources are a tree: kinds, then numbers, then languages.
const LEVELS: usize = 3;
const MOST_ENTRIES: usize = 4096;
/// Raw data, which is what the shaders are kept as.
const RAW: usize = 10;

/// All resources of a level as their number and where they are, relative to the start of the resources.
fn entries(file: &Bytes, start: usize, at: usize) -> Option<Vec<(usize, usize)>> {
    let table = start.checked_add(at)?;
    let count = file.half(table + 12)? + file.half(table + 14)?;
    let entry = |i: usize| Some((file.word(table + 16 + i * 8)?, file.word(table + 20 + i * 8)?));
    (0..count.min(MOST_ENTRIES)).map(entry).collect()
}

/// The instructions of a compiled shader, with its two words of header.
fn instructions(file: &Bytes, at: usize) -> Option<Vec<u32>> {
    if file.0.get(at..at.checked_add(4)?)? != b"DXBC" {
        return None;
    }
    let count = file.word(at + 28)?.min(64);
    let parts = (0..count).filter_map(|i| at.checked_add(file.word(at + 32 + i * 4)?));
    for part in parts {
        if matches!(file.0.get(part..part.checked_add(4)?)?, b"SHEX" | b"SHDR") {
            let code = file.0.get(part + 8..part.checked_add(8)?.checked_add(file.word(part + 4)?)?)?;
            return Some(code.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect());
        }
    }
    None
}

impl Library {
    pub fn read(file: &[u8]) -> Option<Library> {
        const DIRECTORY: usize = 1 << 31;
        let file = Bytes(file);
        let head = file.word(0x3c)?;
        if file.0.get(..2)? != b"MZ" || file.0.get(head..head.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        let optional = head + 24;
        // Only the kind for 64 bits.
        if file.half(optional)? != 0x20b {
            return None;
        }
        let address = file.word(optional + 112 + 2 * 8)?;
        let sections = optional + file.half(head + 20)?;
        let place = |address: usize| {
            (0..file.half(head + 6)?).find_map(|i| {
                let section = sections + i * 40;
                let inside = address.checked_sub(file.word(section + 12)?)?;
                (inside < file.word(section + 16)?).then_some(inside + file.word(section + 20)?)
            })
        };
        let start = place(address)?;
        let mut found = vec![(0, DIRECTORY)];
        for level in 0..LEVELS {
            let mut next = Vec::new();
            for (number, at) in found {
                if at & DIRECTORY == 0 {
                    continue;
                }
                for (own, at) in entries(&file, start, at & !DIRECTORY)? {
                    if level != 0 || own == RAW {
                        next.push((if level == 1 { own } else { number }, at));
                    }
                }
            }
            found = next;
        }
        let shader = |(number, at): (usize, usize)| {
            let data = place(file.word(start.checked_add(at)?)?)?;
            Some((number as u32, instructions(&file, data)?))
        };
        Some(Library(found.into_iter().filter(|f| f.1 & DIRECTORY == 0).filter_map(shader).collect()))
    }

    pub fn shader(&self, number: u32) -> Option<&[u32]> {
        self.0.get(&number).map(Vec::as_slice)
    }
}

#[test]
fn other_files_are_refused() {
    assert!(Library::read(b"").is_none());
    assert!(Library::read(b"MZ").is_none());
    let mut file = vec![0xffu8; 4096];
    file[..2].copy_from_slice(b"MZ");
    assert!(Library::read(&file).is_none());
    file[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    file[0x80..0x84].copy_from_slice(b"PE\0\0");
    file[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
    assert!(Library::read(&file).is_none());
}
