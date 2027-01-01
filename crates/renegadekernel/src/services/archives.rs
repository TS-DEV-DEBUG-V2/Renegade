// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/archives.rs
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

//! Data that belongs to the system. Programs open some of it themselves. None of the console's own is here or needed:
//! what programs ask for is made here, with nothing in it that would stop them.

use std::sync::Arc;

use renegadeloader::data::Data;

/// Words that others should not see.
const WORDS: u64 = 0x0100_0000_0000_0823;

/// What the faces of players are made of.
const FACES: u64 = 0x0100_0000_0000_0802;

/// The data with this number, if it can be made.
pub fn archive(id: u64) -> Option<Arc<Data>> {
    match id {
        WORDS => Some(Arc::new(Data::made(words()))),
        FACES => Some(Arc::new(Data::made(faces()))),
        _ => None,
    }
}

/// A gzip file with these bytes as they are, not made any smaller.
fn gzip(data: &[u8]) -> Vec<u8> {
    let size = u16::try_from(data.len()).expect("one block has no more");
    let sum = !data.iter().fold(u32::MAX, |sum, &byte| {
        (0..8).fold(sum ^ byte as u32, |c, _| c >> 1 ^ if c & 1 != 0 { 0xedb8_8320 } else { 0 })
    });
    // Then the last block, which is a stored one.
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff, 1];
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&(!size).to_le_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(&sum.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Lists of words, for every language and for all together, each as the tables that programs search. Without any words,
/// all numbers in them are zero, and the end of what is read is well before the end of the file.
fn words() -> Vec<(String, Vec<u8>)> {
    const LANGUAGES: usize = 16;
    const SIZE: usize = 0x400;
    let kinds = ["b1_nx", "b2_nx", "not_b_nx"];
    let languages = (0..LANGUAGES).map(|i| i.to_string()).chain(["common".into()]);
    let names = languages.flat_map(|language| kinds.map(|kind| format!("ac_{language}_{kind}")));
    let nothing = gzip(&[0; SIZE]);
    let mut files: Vec<_> = names.map(|name| (name, nothing.clone())).collect();
    files.push(("version.dat".into(), 1u32.to_be_bytes().into()));
    files
}

/// Pictures and shapes for faces, in two qualities. There are none of either in them, which their starts say.
fn faces() -> Vec<(String, Vec<u8>)> {
    const SIZE: usize = 0x400;
    let nothing = |kind: &[u8; 4]| {
        let mut file = [&kind[..], &1u32.to_le_bytes()].concat();
        file.resize(SIZE, 0);
        file
    };
    let pictures = ["LowLinear", "LowSRGB", "MidLinear", "MidSRGB"].map(|name| (format!("NXTexture{name}.dat"), nothing(b"NFTR")));
    let shapes = ["High", "Mid"].map(|name| (format!("Shape{name}.dat"), nothing(b"NFSR")));
    pictures.into_iter().chain(shapes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_there() {
        assert!(archive(WORDS).is_some_and(|data| data.size() > 51 * 0x400) && archive(1).is_none());
        assert_eq!(words().len(), 17 * 3 + 1);
        assert!(archive(FACES).is_some() && faces().iter().all(|f| f.1.starts_with(if f.0.starts_with("Shape") { b"NFSR\x01" } else { b"NFTR\x01" })));
        // As other programs write it.
        let known = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff, 1, 3, 0, 0xfc, 0xff, b'a', b'b', b'c', 0xc2, 0x41, 0x24, 0x35, 3, 0, 0, 0];
        assert_eq!(gzip(b"abc"), known);
    }
}
