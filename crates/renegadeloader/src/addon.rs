// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/addon.rs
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

//! Add-ons of games, such as new areas and clothes. Each has data of its own and a number, and no program. Like games,
//! they have to be decrypted already.

use std::path::{Path, PathBuf};

use crate::data::{Data, Piece};
use crate::package::{card, is_game_folder, long, partition, word, PackageError};

pub struct AddOn {
    /// The whole number. It is a bit above the one of the game.
    pub id: u64,
    pub data: Data,
}

const KINDS: [&str; 3] = ["nsp", "xci", "nca"];

fn has_kind(path: &Path) -> bool {
    path.extension().is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))
}

/// Whether the name of a file or folder says that it has add-ons for what lies next to it.
pub fn is_add_on(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let name = KINDS.iter().find_map(|k| name.strip_suffix(k)?.strip_suffix('.')).unwrap_or(&name);
    name == "dlc" || name.ends_with(".dlc")
}

/// Everything with add-ons for a game: in `dlc` in its folder, or in `name.dlc` or `name.dlc.nsp` next to its file.
pub fn find(game: &Path) -> Vec<PathBuf> {
    let base = if game.is_dir() {
        // The folder with the programs can be chosen as well.
        let folder = if is_game_folder(game) { Some(game) } else { game.parent() };
        let Some(folder) = folder else { return Vec::new() };
        folder.join("dlc")
    } else {
        game.with_extension("dlc")
    };
    let mut found: Vec<PathBuf> = KINDS
        .iter()
        .map(|k| {
            let mut name = base.clone().into_os_string();
            name.push(format!(".{k}"));
            PathBuf::from(name)
        })
        .filter(|p| p.is_file())
        .collect();
    let inside = std::fs::read_dir(&base).into_iter().flatten().flatten().map(|e| e.path());
    let mut inside: Vec<_> = inside.filter(|p| has_kind(p) || number_of(p).is_some()).collect();
    inside.sort();
    found.extend(inside);
    found
}

/// The number that an extracted add-on has as the name of its folder.
fn number_of(path: &Path) -> Option<u64> {
    const DIGITS: usize = 16;
    let digits = path.file_name()?.to_str()?.get(..DIGITS)?;
    path.is_dir().then(|| u64::from_str_radix(digits, 16).ok()).flatten()
}

/// All add-ons in a file, or the one in an extracted folder.
pub fn open(path: &Path) -> Result<Vec<AddOn>, PackageError> {
    if let Some(id) = number_of(path) {
        let inner = path.join("romfs");
        let data = Data::folder(if inner.is_dir() { &inner } else { path })?;
        return Ok(vec![AddOn { id, data }]);
    }
    let whole = Piece::open(path)?;
    let files = match card(&whole)? {
        Some(partitions) => match partitions.iter().find(|(name, _)| name == "secure") {
            Some((_, secure)) => partition(secure)?,
            None => None,
        },
        None => partition(&whole)?,
    };
    let Some(files) = files else { return Ok(content(&whole)?.into_iter().collect()) };
    let contents = files.iter().filter(|(name, _)| name.ends_with(".nca"));
    contents.filter_map(|(_, piece)| content(piece).transpose()).collect()
}

/// `None` if it is something else, such as a description.
fn content(piece: &Piece) -> Result<Option<AddOn>, PackageError> {
    const DAMAGED: PackageError = PackageError::Damaged("the add-on's header is damaged");
    const HEADER: u64 = 0xc00;
    const UNIT: u64 = 0x200;
    /// Data, for one title or for all.
    const KINDS: [u8; 2] = [4, 5];
    const DATA: [u8; 2] = [0, 3];
    const DATA_HEADER: u64 = 0x50;
    let header = piece.bytes(0, HEADER).map_err(|_| DAMAGED)?;
    if &header[0x200..0x204] != b"NCA3" {
        return Err(PackageError::Encrypted);
    }
    if !KINDS.contains(&header[0x205]) {
        return Ok(None);
    }
    for i in 0..4 {
        let place = 0x240 + i * 0x10;
        let (start, end) = (word(&header, place) as u64 * UNIT, word(&header, place + 4) as u64 * UNIT);
        let info = &header[0x400 + i * 0x200..][..0x200];
        if start == 0 || info[2..4] != DATA {
            continue;
        }
        let section = end.checked_sub(start).and_then(|size| piece.part(start, size)).ok_or(DAMAGED)?;
        // Behind the hashes.
        let data = section.part(long(info, 0x90), long(info, 0x98)).ok_or(DAMAGED)?;
        if data.bytes(0, 8).map_err(|_| DAMAGED)? != DATA_HEADER.to_le_bytes() {
            return Err(PackageError::Encrypted);
        }
        return Ok(Some(AddOn { id: long(&header, 0x210), data: Data::image(data) }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_folders() {
        let root = std::env::temp_dir().join(format!("renegade-addons-{}", std::process::id()));
        let folder = root.join("game.dlc");
        std::fs::create_dir_all(folder.join("0100aaaabbbb1002 clothes/romfs")).unwrap();
        std::fs::write(folder.join("0100aaaabbbb1002 clothes/romfs/hat"), b"red").unwrap();
        let mut nca = vec![0; 0xe00];
        nca[0x200..0x204].copy_from_slice(b"NCA3");
        nca[0x205] = 5;
        nca[0x210..0x218].copy_from_slice(&0x0100_aaaa_bbbb_1001u64.to_le_bytes());
        nca[0x240..0x248].copy_from_slice(&[6, 0, 0, 0, 7, 0, 0, 0]);
        nca[0x402..0x404].copy_from_slice(&[0, 3]);
        nca[0x490..0x498].copy_from_slice(&0x20u64.to_le_bytes());
        nca[0x498..0x4a0].copy_from_slice(&0x60u64.to_le_bytes());
        nca[0xc20] = 0x50;
        std::fs::write(folder.join("area.nca"), &nca).unwrap();
        let encrypted = root.join("game.dlc.nca");
        std::fs::write(&encrypted, vec![7; 0xe00]).unwrap();

        let found = find(&root.join("game.nsp"));
        assert_eq!(found.len(), 3);
        assert!(matches!(open(&found[0]), Err(PackageError::Encrypted)));
        let ids: Vec<u64> = found[1..].iter().flat_map(|p| open(p).unwrap()).map(|a| a.id).collect();
        assert_eq!(ids, [0x0100_aaaa_bbbb_1002, 0x0100_aaaa_bbbb_1001]);
        assert!(is_add_on(&folder) && is_add_on(&encrypted) && !is_add_on(&root.join("game.nsp")));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
