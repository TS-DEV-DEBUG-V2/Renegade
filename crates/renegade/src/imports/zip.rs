// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/imports/zip.rs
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

//! Reading ZIP archives, as far as saves need it.

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use flate2::read::DeflateDecoder;
use flate2::Crc;

/// No save is larger, so an archive that claims it is broken or a trap.
const MOST_BYTES: u64 = 1 << 30;
const MOST_FILES: usize = 20_000;

pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "the archive is broken")
}

fn number(bytes: &[u8], at: usize, size: usize) -> io::Result<usize> {
    let part = at.checked_add(size).and_then(|end| bytes.get(at..end)).ok_or_else(broken)?;
    Ok(part.iter().rev().fold(0, |n, &b| n << 8 | b as usize))
}

/// Where a file goes. Names that lead out of the folder are refused.
fn inside(name: &str) -> io::Result<PathBuf> {
    let path = PathBuf::from(name.replace('\\', "/"));
    let is_fine = path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) && !name.contains(':');
    if is_fine { Ok(path) } else { Err(io::Error::other(format!("the archive has a file at a forbidden place: {name}"))) }
}

pub fn unpack(bytes: &[u8], to: &Path) -> io::Result<()> {
    const END: usize = 22;
    let number = |at, size| number(bytes, at, size);
    // The list of files is at the end, and a note may follow.
    let first = bytes.len().saturating_sub(END + 0xffff);
    let ends = (first..=bytes.len().saturating_sub(END)).rev();
    let end = ends.into_iter().find(|&at| bytes[at..].starts_with(b"PK\x05\x06")).ok_or_else(broken)?;
    let (count, mut at) = (number(end + 10, 2)?, number(end + 16, 4)?);
    if count > MOST_FILES {
        return Err(io::Error::other("the archive has too many files for a save"));
    }
    let mut room = MOST_BYTES;
    for _ in 0..count {
        if !bytes.get(at..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
            return Err(broken());
        }
        let (flags, method, sum) = (number(at + 8, 2)?, number(at + 10, 2)?, number(at + 16, 4)? as u32);
        let (packed, size, start) = (number(at + 20, 4)?, number(at + 24, 4)?, number(at + 42, 4)?);
        let lengths = [number(at + 28, 2)?, number(at + 30, 2)?, number(at + 32, 2)?];
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + lengths[0]).ok_or_else(broken)?).into_owned();
        at += 46 + lengths.iter().sum::<usize>();
        let place = to.join(inside(&name)?);
        if name.ends_with(['/', '\\']) {
            fs::create_dir_all(place)?;
            continue;
        }
        if flags & 1 != 0 {
            return Err(io::Error::other("the archive has a password"));
        }
        // The names there can have other lengths than in the list.
        let data = start + 30 + number(start + 26, 2)? + number(start + 28, 2)?;
        let data = data.checked_add(packed).and_then(|end| bytes.get(data..end)).ok_or_else(broken)?;
        room = room.checked_sub(size as u64).ok_or_else(|| io::Error::other("the archive is too large for a save"))?;
        let mut out = Vec::new();
        match method {
            0 => out.extend_from_slice(data),
            8 => drop(DeflateDecoder::new(data).take(size as u64 + 1).read_to_end(&mut out)?),
            _ => return Err(io::Error::other("the archive is packed in a way that is not supported")),
        }
        let mut check = Crc::new();
        check.update(&out);
        if out.len() != size || check.sum() != sum {
            return Err(broken());
        }
        fs::create_dir_all(place.parent().unwrap_or(to))?;
        fs::write(place, out)?;
    }
    Ok(())
}

#[test]
fn no_file_leaves_the_folder() {
    for bad in ["../a", "/a", "a/../../b", "C:/a", "..\\a"] {
        assert!(inside(bad).is_err(), "{bad}");
    }
    assert_eq!(inside("a/b").unwrap(), PathBuf::from("a/b"));
}

#[test]
fn broken_archives_are_no_problem() {
    let to = std::env::temp_dir().join("renegade-zip-none");
    for bytes in [&b""[..], b"PK\x03\x04", &[b'P'; 40]] {
        assert!(unpack(bytes, &to).is_err());
    }
    let mut end = b"PK\x05\x06".to_vec();
    end.extend([0, 0, 0, 0, 9, 0, 9, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0]);
    assert!(unpack(&end, &to).is_err());
}
