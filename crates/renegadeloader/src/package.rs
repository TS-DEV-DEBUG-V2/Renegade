// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/package.rs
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

//! Games in the files they come in: NSP and XCI, and the NCA files inside. Layouts follow Switchbrew.
//!
//! Only content that is already decrypted can be read. Renegade has no keys, takes none, and tells apart what is
//! encrypted only by it not making sense.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::data::{Data, Piece};
use crate::dump;
use crate::update::Patch;

/// What a game consists of for the kernel.
pub struct Package {
    /// The executables and `main.npdm`, by name.
    pub programs: Vec<(String, Piece)>,
    pub data: Option<Data>,
    /// The part of the file with the data and its hashes, which updates refer to.
    pub(crate) section: Option<Piece>,
    /// Only in updates.
    pub(crate) patch: Option<Patch>,
}

impl Package {
    /// Whether it only has what changed, and cannot run without the game.
    pub fn is_update(&self) -> bool {
        self.patch.is_some()
    }
}

#[derive(Debug)]
pub enum PackageError {
    Host(io::Error),
    Damaged(&'static str),
    Encrypted,
    NoProgram,
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackageError::Host(error) => error.fmt(f),
            PackageError::Damaged(what) => write!(f, "{what}"),
            PackageError::Encrypted => {
                f.write_str("this file is still encrypted. Renegade does not decrypt anything, and only opens decrypted content")
            }
            PackageError::NoProgram => f.write_str("there is no program in this file. It may be an update or an add-on"),
        }
    }
}

impl std::error::Error for PackageError {}

impl From<io::Error> for PackageError {
    fn from(error: io::Error) -> PackageError {
        PackageError::Host(error)
    }
}

type Result<T> = std::result::Result<T, PackageError>;

pub(crate) fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

pub(crate) fn long(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

/// The files of a PFS0 or HFS0 partition. `None` if it is neither.
pub(crate) fn partition(piece: &Piece) -> Result<Option<Vec<(String, Piece)>>> {
    const HEADER: u64 = 0x10;
    const MOST_FILES: u64 = 0x1_0000;
    const MOST_NAMES: u64 = 0x100_0000;
    const DAMAGED: PackageError = PackageError::Damaged("the list of files in it is damaged");
    if piece.size() < HEADER {
        return Ok(None);
    }
    let header = piece.bytes(0, HEADER)?;
    let entry_size = match &header[..4] {
        b"PFS0" => 0x18,
        b"HFS0" => 0x40,
        _ => return Ok(None),
    };
    let (count, names_size) = (word(&header, 4) as u64, word(&header, 8) as u64);
    if count > MOST_FILES || names_size > MOST_NAMES {
        return Err(DAMAGED);
    }
    let entries = piece.bytes(HEADER, count * entry_size)?;
    let names = piece.bytes(HEADER + count * entry_size, names_size)?;
    let start = HEADER + count * entry_size + names_size;
    let files = entries.chunks_exact(entry_size as usize).map(|entry| {
        let name = names.get(word(entry, 16) as usize..).ok_or(DAMAGED)?;
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        let at = start.checked_add(long(entry, 0)).ok_or(DAMAGED)?;
        let content = piece.part(at, long(entry, 8)).ok_or(DAMAGED)?;
        Ok((String::from_utf8_lossy(&name[..end]).into_owned(), content))
    });
    files.collect::<Result<_>>().map(Some)
}

/// The partitions of a game card. Some copies have the card's keys in front.
pub(crate) fn card(piece: &Piece) -> Result<Option<Vec<(String, Piece)>>> {
    const MAGIC_AT: u64 = 0x100;
    const PARTITIONS_AT: usize = 0x30;
    const KEYS_SIZE: u64 = 0x1000;
    for front in [0, KEYS_SIZE] {
        let Some(card) = piece.size().checked_sub(front).and_then(|size| piece.part(front, size)) else { continue };
        let Ok(header) = card.bytes(MAGIC_AT, 0x40) else { continue };
        if &header[..4] != b"HEAD" {
            continue;
        }
        let start = long(&header, PARTITIONS_AT);
        let root = card.size().checked_sub(start).and_then(|size| card.part(start, size));
        let root = root.ok_or(PackageError::Damaged("the game card's header is damaged"))?;
        return partition(&root);
    }
    Ok(None)
}

/// What one NCA has: its programs and its data. `None` if it is not for programs.
fn content(piece: &Piece) -> Result<Option<Package>> {
    const HEADER: u64 = 0xc00;
    const UNIT: u64 = 0x200;
    const PROGRAM: u8 = 0;
    const DAMAGED: PackageError = PackageError::Damaged("the content's header is damaged");
    let header = piece.bytes(0, HEADER).map_err(|_| DAMAGED)?;
    if &header[0x200..0x204] != b"NCA3" {
        return Err(PackageError::Encrypted);
    }
    if header[0x205] != PROGRAM {
        return Ok(None);
    }
    let mut package = Package { programs: Vec::new(), data: None, section: None, patch: None };
    for i in 0..4 {
        let place = 0x240 + i * 0x10;
        let (start, end) = (word(&header, place) as u64 * UNIT, word(&header, place + 4) as u64 * UNIT);
        if start == 0 {
            continue;
        }
        let section = end.checked_sub(start).and_then(|size| piece.part(start, size)).ok_or(DAMAGED)?;
        let info = &header[0x400 + i * 0x200..][..0x200];
        // Behind the hashes, which are not checked, as copies on a disk do not wear out like cards.
        let inner = |at: usize| section.part(long(info, at), long(info, at + 8)).ok_or(DAMAGED);
        const FILES: (u8, u8) = (1, 2);
        const DATA: (u8, u8) = (0, 3);
        match (info[2], info[3]) {
            FILES => {
                let files = partition(&inner(0x40)?)?.ok_or(PackageError::Encrypted)?;
                // The other one with this layout is the logo.
                if files.iter().any(|(name, _)| name == "main.npdm") {
                    package.programs = files;
                }
            }
            DATA => {
                const DATA_HEADER: u64 = 0x50;
                package.patch = Patch::new(&section, info)?;
                if package.is_update() {
                    continue;
                }
                let data = inner(0x90)?;
                if data.bytes(0, 8).map_err(|_| DAMAGED)? != DATA_HEADER.to_le_bytes() {
                    return Err(PackageError::Encrypted);
                }
                package.data = Some(Data::image(data));
                package.section = Some(section);
            }
            _ => {}
        }
    }
    Ok((!package.programs.is_empty()).then_some(package))
}

/// Names that tools give to the folders with the programs and the data. Some number the sections of the content.
const FOLDERS: [(&str, &str); 2] = [("exefs", "romfs"), ("0", "1")];

/// The programs of a game that lies in a folder, and where its data would be.
fn inside(path: &Path) -> Option<(PathBuf, PathBuf)> {
    plain(path).or_else(|| plain(&dump::game_in(path)?))
}

fn plain(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let found = FOLDERS.iter().find(|(programs, _)| path.join(programs).join("main.npdm").is_file())?;
    Some((path.join(found.0), path.join(found.1)))
}

/// Whether a game's programs are right in a folder, and not in one of the contents of a package.
pub(crate) fn is_plain_game(path: &Path) -> bool {
    plain(path).is_some()
}

/// Whether a folder has a game in it that `open_folder` takes.
pub fn is_game_folder(path: &Path) -> bool {
    inside(path).is_some()
}

/// Opens a folder with the programs and the data of a game in folders of their own, or the one with the programs.
pub fn open_folder(path: &Path) -> Result<Package> {
    const NO_GAME: PackageError = PackageError::Damaged("this folder has no exefs folder with main and main.npdm in it");
    let (programs, data) = match inside(path) {
        Some(found) => found,
        None if path.join("main.npdm").is_file() => {
            let name = path.file_name().unwrap_or_default();
            let beside = FOLDERS.iter().find(|f| name == f.0).map_or("romfs", |f| f.1);
            (path.to_path_buf(), path.with_file_name(beside))
        }
        None => return Err(NO_GAME),
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&programs)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            files.push((entry.file_name().to_string_lossy().into_owned(), Piece::open(&entry.path())?));
        }
    }
    let image = data.with_extension("bin");
    let data = if data.is_dir() {
        Some(Data::folder(&data)?)
    } else if image.is_file() {
        Some(Data::image(Piece::open(&image)?))
    } else {
        None
    };
    Ok(Package { programs: files, data, section: None, patch: None })
}

/// Opens an NSP, XCI or NCA file.
pub fn open(path: &Path) -> Result<Package> {
    let whole = Piece::open(path)?;
    let files = match card(&whole)? {
        Some(partitions) => {
            let secure = partitions.iter().find(|(name, _)| name == "secure");
            let secure = secure.ok_or(PackageError::Damaged("the game card has no partition for the game"))?;
            partition(&secure.1)?.ok_or(PackageError::Damaged("the game card's list of files is damaged"))?
        }
        None => match partition(&whole)? {
            Some(files) => files,
            None => return content(&whole)?.ok_or(PackageError::NoProgram),
        },
    };
    // Some programs are packed without the layer in between.
    if files.iter().any(|(name, _)| name == "main.npdm") {
        return Ok(Package { programs: files, data: None, section: None, patch: None });
    }
    let mut encrypted = false;
    for (name, piece) in &files {
        // The others describe the content, or are for the shop.
        if !name.ends_with(".nca") {
            continue;
        }
        match content(piece) {
            Ok(Some(package)) => return Ok(package),
            Ok(None) => {}
            Err(PackageError::Encrypted) => encrypted = true,
            Err(error) => return Err(error),
        }
    }
    Err(if encrypted { PackageError::Encrypted } else { PackageError::NoProgram })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(magic: &[u8; 4], files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut entries, mut names, mut body) = (Vec::new(), Vec::new(), Vec::new());
        for (name, data) in files {
            entries.extend((body.len() as u64).to_le_bytes());
            entries.extend((data.len() as u64).to_le_bytes());
            entries.extend((names.len() as u32).to_le_bytes());
            entries.extend(vec![0; if magic == b"HFS0" { 0x2c } else { 4 }]);
            names.extend(name.bytes().chain([0]));
            body.extend_from_slice(data);
        }
        let numbers = [files.len() as u32, names.len() as u32, 0].map(u32::to_le_bytes).concat();
        [&magic[..], &numbers, &entries, &names, &body].concat()
    }

    fn nca(kind: u8, exefs: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 0xc00];
        out[0x200..0x204].copy_from_slice(b"NCA3");
        out[0x205] = kind;
        for (i, (section, fields, inner)) in [(exefs, [1, 2], 0x40), (data, [0, 3], 0x90)].into_iter().enumerate() {
            let start = out.len();
            // The content starts after some hashes.
            out.extend([0xaa; 0x20]);
            out.extend_from_slice(section);
            out.resize(out.len().next_multiple_of(0x200), 0);
            let end = out.len();
            for (at, v) in [(0x240 + i * 16, start), (0x244 + i * 16, end)] {
                out[at..at + 4].copy_from_slice(&(v as u32 / 0x200).to_le_bytes());
            }
            let info = 0x400 + i * 0x200;
            out[info + 2..info + 4].copy_from_slice(&fields);
            out[info + inner..info + inner + 8].copy_from_slice(&0x20u64.to_le_bytes());
            out[info + inner + 8..info + inner + 16].copy_from_slice(&(section.len() as u64).to_le_bytes());
        }
        out
    }

    fn open_bytes(name: &str, bytes: &[u8]) -> Result<Package> {
        let path = std::env::temp_dir().join(format!("renegade-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let opened = open(&path);
        // On Windows this waits until nobody has the file open any more.
        let _ = std::fs::remove_file(&path);
        opened
    }

    fn check(package: Package) {
        let names: Vec<_> = package.programs.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, ["main", "main.npdm"]);
        assert_eq!(package.programs[0].1.bytes(0, 4).unwrap(), b"code");
        let data = package.data.unwrap();
        let mut end = [0; 4];
        data.read(data.size() - 4, &mut end).unwrap();
        assert_eq!(&end, b"tail");
    }

    fn game() -> Vec<u8> {
        let exefs = pack(b"PFS0", &[("main", b"code"), ("main.npdm", b"META")]);
        let data = [&0x50u64.to_le_bytes()[..], &[0; 0x100], b"tail"].concat();
        nca(0, &exefs, &data)
    }

    #[test]
    fn decrypted_packages_open() {
        let game = game();
        let other = nca(1, &pack(b"PFS0", &[]), &[0; 8]);
        let files: [(&str, &[u8]); 3] = [("a.cnmt.nca", &other), ("b.nca", &game), ("c.tik", b"ticket")];
        check(open_bytes("a.nca", &game).unwrap());
        check(open_bytes("b.nsp", &pack(b"PFS0", &files)).unwrap());
        let root = pack(b"HFS0", &[("update", &pack(b"HFS0", &[])), ("secure", &pack(b"HFS0", &files))]);
        let mut card = vec![0; 0x200];
        card[0x100..0x104].copy_from_slice(b"HEAD");
        card[0x130..0x138].copy_from_slice(&0x200u64.to_le_bytes());
        card.extend(root);
        check(open_bytes("c.xci", &card).unwrap());
        check(open_bytes("d.xci", &[vec![0; 0x1000], card].concat()).unwrap());
        assert!(matches!(open_bytes("e.nsp", &pack(b"PFS0", &files[..1])), Err(PackageError::NoProgram)));
    }

    #[test]
    fn folders_open_whatever_their_names() {
        let root = std::env::temp_dir().join(format!("renegade-folders-{}", std::process::id()));
        for (programs, data) in FOLDERS {
            let game = root.join(programs);
            std::fs::create_dir_all(game.join(programs)).unwrap();
            std::fs::create_dir_all(game.join(data)).unwrap();
            for name in ["main", "main.npdm"] {
                std::fs::write(game.join(programs).join(name), b"code").unwrap();
            }
            std::fs::write(game.join(data).join("file"), b"tail").unwrap();
            assert!(is_game_folder(&game) && !is_game_folder(&root));
            for path in [game.clone(), game.join(programs)] {
                let package = open_folder(&path).unwrap();
                assert!(package.programs.len() == 2 && package.data.is_some(), "{}", path.display());
            }
        }
        assert!(open_folder(&root).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn encrypted_packages_are_told_apart() {
        let scrambled = |bytes: &[u8]| -> Vec<u8> { bytes.iter().enumerate().map(|(i, b)| b ^ (i * 31 + 7) as u8).collect() };
        let game = game();
        let whole = scrambled(&game);
        assert!(matches!(open_bytes("f.nsp", &pack(b"PFS0", &[("a.nca", &whole)])), Err(PackageError::Encrypted)));
        // Only the header is readable.
        let sections = [&game[..0xc00], &scrambled(&game[0xc00..])].concat();
        assert!(matches!(open_bytes("g.nca", &sections), Err(PackageError::Encrypted)));
    }

    #[test]
    fn damaged_packages_are_errors() {
        let good = pack(b"PFS0", &[("b.nca", &game())]);
        for at in (0..0x60).chain(0x260..0x2a0).chain(0x440..0x4f0) {
            let mut bad = good.clone();
            bad[at] ^= 0xff;
            let _ = open_bytes("h.nsp", &bad);
        }
        for size in [0, 3, 0x10, 0x30, 0x200, good.len() - 1] {
            assert!(open_bytes("i.nsp", &good[..size]).is_err(), "{size}");
        }
    }
}
