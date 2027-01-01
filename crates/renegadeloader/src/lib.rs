// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/lib.rs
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

//! Switch executables: NSO (retail titles) and NRO (homebrew), and the packages that games come in. Input is untrusted,
//! so every offset is checked.

pub mod addon;
pub mod data;
pub mod dump;
mod lz4;
pub mod mods;
pub mod package;
pub mod pages;
pub mod update;

/// Far above any real module, this keeps a damaged header from asking for gigabytes.
const MAX_IMAGE: usize = 1 << 30;
const PAGE: usize = 0x1000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    BadMagic,
    Truncated,
    BadSegment,
    BadCompression,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::BadMagic => "not an NSO or NRO file",
            Error::Truncated => "the file is truncated",
            Error::BadSegment => "a segment is misaligned, overlapping or too large",
            Error::BadCompression => "a compressed segment is damaged",
        })
    }
}

impl std::error::Error for Error {}

/// Page-aligned offset and size inside the image.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Segment {
    pub offset: usize,
    pub size: usize,
}

/// A module laid out as it sits in guest memory, .bss included.
#[derive(Debug)]
pub struct Module {
    pub image: Vec<u8>,
    pub text: Segment,
    pub rodata: Segment,
    pub data: Segment,
    pub build_id: [u8; 32],
}

/// What homebrew says about itself.
pub struct Title {
    pub name: String,
    pub author: String,
    pub version: String,
}

/// Part of an NRO file after the program, which consoles do not load. `which` is 0 for the icon and 1 for the title.
fn asset(file: &[u8], which: usize) -> Option<&[u8]> {
    let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    let assets = word(0x18)?;
    if file.get(0x10..0x14)? != b"NRO0" || file.get(assets..assets.checked_add(4)?)? != b"ASET" {
        return None;
    }
    // Offsets and sizes have 64 bits, but no file is that long.
    let place = assets + 8 + which * 0x10;
    let start = assets.checked_add(word(place)?)?;
    file.get(start..start.checked_add(word(place + 8)?)?).filter(|a| !a.is_empty())
}

/// The title of an NRO file.
pub fn title(file: &[u8]) -> Option<Title> {
    title_in(asset(file, 1)?)
}

/// The title in a `control.nacp`: the first of the languages that has one.
fn title_in(control: &[u8]) -> Option<Title> {
    const VERSION: usize = 0x3060;
    const LANGUAGES: usize = 16;
    const LANGUAGE_SIZE: usize = 0x300;
    let text = |at: usize, size: usize| {
        let bytes = control.get(at..at + size)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(size);
        Some(String::from_utf8_lossy(&bytes[..end]).trim().to_string())
    };
    let language = |i: usize| Some((text(i, 0x200)?, text(i + 0x200, 0x100)?));
    let (name, author) = (0..LANGUAGES).filter_map(|i| language(i * LANGUAGE_SIZE)).find(|t| !t.0.is_empty())?;
    Some(Title { name, author, version: text(VERSION, 0x10)? })
}

/// The picture of an NRO file, as a JPEG file.
pub fn icon(file: &[u8]) -> Option<&[u8]> {
    asset(file, 0).filter(|a| a.starts_with(&[0xff, 0xd8]))
}

pub fn load(file: &[u8]) -> Result<Module, Error> {
    if file.get(..4) == Some(b"NSO0") {
        load_nso(file)
    } else if file.get(0x10..0x14) == Some(b"NRO0") {
        load_nro(file)
    } else {
        Err(Error::BadMagic)
    }
}

/// What the kernel needs from `main.npdm`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Npdm {
    pub program_id: u64,
    pub priority: u8,
    pub core: u8,
    pub stack_size: u32,
    /// Memory that the kernel keeps for the page tables of a program that places its memory itself.
    pub system_resource: u32,
    pub addresses: Addresses,
}

/// How long the addresses of a program are, and with them its registers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Addresses {
    Large,
    Small,
    SmallWithMoreHeap,
}

pub fn npdm(file: &[u8]) -> Result<Npdm, Error> {
    if file.get(..4) != Some(b"META") {
        return Err(Error::BadMagic);
    }
    let header = slice(file, 0, 0x80)?;
    let aci0 = u32_at(file, 0x70)?;
    let id = slice(file, aci0.checked_add(0x10).ok_or(Error::Truncated)?, 8)?;
    Ok(Npdm {
        program_id: u64::from_le_bytes(id.try_into().unwrap()),
        priority: header[0xe],
        core: header[0xf],
        stack_size: u32_at(file, 0x1c)? as u32,
        system_resource: u32_at(file, 0x14)? as u32,
        // The lowest bit is for 64-bit code. Those after it say how much of the addresses can be used.
        addresses: match (header[0xc] & 1, header[0xc] >> 1 & 7) {
            (1, _) => Addresses::Large,
            (_, 2) => Addresses::SmallWithMoreHeap,
            _ => Addresses::Small,
        },
    })
}

fn u32_at(file: &[u8], at: usize) -> Result<usize, Error> {
    let bytes = file.get(at..at + 4).ok_or(Error::Truncated)?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
}

fn slice(file: &[u8], at: usize, size: usize) -> Result<&[u8], Error> {
    file.get(at..at.checked_add(size).ok_or(Error::Truncated)?).ok_or(Error::Truncated)
}

fn build_id(file: &[u8]) -> Result<[u8; 32], Error> {
    Ok(slice(file, 0x40, 32)?.try_into().unwrap())
}

fn load_nso(file: &[u8]) -> Result<Module, Error> {
    let flags = u32_at(file, 0xc)?;
    let mut parts = Vec::new();
    for i in 0..3 {
        let header = 0x10 + i * 0x10;
        let (from, offset, size) = (u32_at(file, header)?, u32_at(file, header + 4)?, u32_at(file, header + 8)?);
        if size > MAX_IMAGE {
            return Err(Error::BadSegment);
        }
        let bytes = if flags >> i & 1 != 0 {
            lz4::decompress(slice(file, from, u32_at(file, 0x60 + i * 4)?)?, size).ok_or(Error::BadCompression)?
        } else {
            slice(file, from, size)?.to_vec()
        };
        parts.push((offset, bytes));
    }
    build(parts, u32_at(file, 0x3c)?, build_id(file)?)
}

fn load_nro(file: &[u8]) -> Result<Module, Error> {
    let mut parts = Vec::new();
    for i in 0..3 {
        // The file is already laid out like memory.
        let (offset, size) = (u32_at(file, 0x20 + i * 8)?, u32_at(file, 0x24 + i * 8)?);
        parts.push((offset, slice(file, offset, size)?.to_vec()));
    }
    build(parts, u32_at(file, 0x38)?, build_id(file)?)
}

fn build(parts: Vec<(usize, Vec<u8>)>, bss: usize, build_id: [u8; 32]) -> Result<Module, Error> {
    let mut image = Vec::new();
    let mut segments = [Segment { offset: 0, size: 0 }; 3];
    for (i, (offset, bytes)) in parts.into_iter().enumerate() {
        let size = if i == 2 { bytes.len().checked_add(bss).ok_or(Error::BadSegment)? } else { bytes.len() };
        let end = offset.checked_add(size).ok_or(Error::BadSegment)?;
        if offset % PAGE != 0 || offset < image.len() || end > MAX_IMAGE {
            return Err(Error::BadSegment);
        }
        image.resize(offset, 0);
        image.extend_from_slice(&bytes);
        image.resize(end.next_multiple_of(PAGE), 0);
        segments[i] = Segment { offset, size: image.len() - offset };
    }
    let [text, rodata, data] = segments;
    Ok(Module { image, text, rodata, data, build_id })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(file: &mut [u8], at: usize, value: u32) {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn nso() -> Vec<u8> {
        let mut f = vec![0; 0x100];
        f[..4].copy_from_slice(b"NSO0");
        put(&mut f, 0xc, 1);
        // text: "abcabcabcabcZZZZZ" as LZ4, then plain rodata and data.
        let text = [0x35, b'a', b'b', b'c', 3, 0, 0x50, b'Z', b'Z', b'Z', b'Z', b'Z'];
        f.extend_from_slice(&text);
        f.extend_from_slice(b"ro");
        f.extend_from_slice(b"data");
        for (i, (from, offset, size)) in [(0x100, 0, 17), (0x10c, 0x1000, 2), (0x10e, 0x2000, 4)].into_iter().enumerate() {
            put(&mut f, 0x10 + i * 0x10, from);
            put(&mut f, 0x14 + i * 0x10, offset);
            put(&mut f, 0x18 + i * 0x10, size);
        }
        put(&mut f, 0x3c, 0x1000);
        put(&mut f, 0x60, text.len() as u32);
        f
    }

    #[test]
    fn loads_a_compressed_nso() {
        let m = load(&nso()).unwrap();
        assert_eq!(&m.image[..17], b"abcabcabcabcZZZZZ");
        assert_eq!(&m.image[0x1000..0x1002], b"ro");
        assert_eq!(&m.image[0x2000..0x2004], b"data");
        assert_eq!(m.data, Segment { offset: 0x2000, size: 0x2000 });
        assert_eq!(m.image.len(), 0x4000);
    }

    #[test]
    fn reads_npdm() {
        let mut f = vec![0; 0xa0];
        f[..4].copy_from_slice(b"META");
        (f[0xc], f[0xe], f[0xf]) = (0b111, 44, 1);
        put(&mut f, 0x1c, 0x10_0000);
        put(&mut f, 0x70, 0x80);
        put(&mut f, 0x90, 0x1234);
        let mut expected = Npdm {
            program_id: 0x1234,
            priority: 44,
            core: 1,
            stack_size: 0x10_0000,
            system_resource: 0,
            addresses: Addresses::Large,
        };
        assert_eq!(npdm(&f), Ok(expected));
        assert_eq!(npdm(&f[..0x94]), Err(Error::Truncated));
        f[0xc] = 0;
        expected.addresses = Addresses::Small;
        assert_eq!(npdm(&f), Ok(expected));
    }

    #[test]
    fn damaged_files_are_errors() {
        let good = nso();
        for len in 0..good.len() {
            assert!(load(&good[..len]).is_err(), "truncated to {len}");
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0xff;
            let _ = load(&bad);
        }
        let mut overlap = good.clone();
        put(&mut overlap, 0x24, 0);
        assert_eq!(load(&overlap).unwrap_err(), Error::BadSegment);
    }
}
