// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/update.rs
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

//! Updates of games. An update has all programs anew, but only those parts of the data that changed, with a list of
//! which parts to take from the game itself. Like games, updates have to be decrypted already.

use std::path::{Path, PathBuf};

use crate::data::{Data, Piece};
use crate::package::{long, open, open_folder, is_game_folder, word, Package, PackageError};

/// The changed parts of the data.
pub struct Patch {
    section: Piece,
    /// Start in the new data, start in the old or changed parts, and whether it is a changed one. In order.
    parts: Vec<(u64, u64, bool)>,
    end: u64,
    /// Where the files start behind the hashes, and their size.
    inner: (u64, u64),
}

const DAMAGED: PackageError = PackageError::Damaged("the update's list of changes is damaged");

impl Patch {
    /// `info` is what the header says about the section. `None` if it is not a patch.
    pub(crate) fn new(section: &Piece, info: &[u8]) -> Result<Option<Patch>, PackageError> {
        const NODE: u64 = 0x4000;
        const NODE_HEADER: usize = 0x10;
        const ENTRY: usize = 0x14;
        const MOST_NODES: u64 = 0x3ff0 / 8;
        if &info[0x110..0x114] != b"BKTR" {
            return Ok(None);
        }
        let (at, size) = (long(info, 0x100), long(info, 0x108));
        let table = section.part(at, size).ok_or(DAMAGED)?;
        // The first node says where each of the others starts, which they do themselves as well.
        let root = table.bytes(0, NODE).map_err(|_| DAMAGED)?;
        let (nodes, end) = (word(&root, 4) as u64, long(&root, 8));
        // An encrypted list makes no sense.
        if nodes == 0 || nodes > MOST_NODES || (nodes + 1) * NODE > size {
            return Err(PackageError::Encrypted);
        }
        let mut parts = Vec::new();
        for i in 1..=nodes {
            let node = table.bytes(i * NODE, NODE).map_err(|_| DAMAGED)?;
            let count = word(&node, 4) as usize;
            let entries = node[NODE_HEADER..].get(..count.saturating_mul(ENTRY)).ok_or(DAMAGED)?;
            parts.extend(entries.chunks_exact(ENTRY).map(|e| (long(e, 0), long(e, 8), word(e, 16) != 0)));
        }
        let in_order = parts.first().is_some_and(|p| p.0 == 0) && parts.windows(2).all(|p| p[0].0 < p[1].0);
        if !in_order || parts.last().is_some_and(|p| p.0 >= end) {
            return Err(DAMAGED);
        }
        Ok(Some(Patch { section: section.clone(), parts, end, inner: (long(info, 0x90), long(info, 0x98)) }))
    }

    /// The new data. `old` is the section of the game with the data in it, hashes included.
    fn apply(&self, old: &Piece) -> Result<Data, PackageError> {
        let (from, size) = self.inner;
        let to = from.checked_add(size).filter(|&to| to <= self.end).ok_or(DAMAGED)?;
        let mut pieces = Vec::new();
        for (i, &(start, place, changed)) in self.parts.iter().enumerate() {
            let end = self.parts.get(i + 1).map_or(self.end, |p| p.0);
            let (first, last) = (start.max(from), end.min(to));
            if first < last {
                let source = if changed { &self.section } else { old };
                let place = place.checked_add(first - start).ok_or(DAMAGED)?;
                let piece = source.part(place, last - first);
                pieces.push(piece.ok_or(PackageError::Damaged("the update does not belong to this version of the game"))?);
            }
        }
        let data = Data::joined(pieces);
        let mut start = [0; 8];
        data.read(0, &mut start).map_err(|_| DAMAGED)?;
        if start != 0x50u64.to_le_bytes() {
            return Err(PackageError::Damaged("the update is encrypted, or belongs to another game"));
        }
        Ok(data)
    }
}

const KINDS: [&str; 3] = ["nsp", "xci", "nca"];

/// Whether the name of a file or folder says that it is an update for what lies next to it.
pub fn is_update(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let name = KINDS.iter().find_map(|k| name.strip_suffix(k)?.strip_suffix('.')).unwrap_or(&name);
    name == "update" || name.ends_with(".update")
}

/// The update that someone put into the folder of a game, as `update`, or next to its file, as `name.update`.
pub fn find(game: &Path) -> Option<PathBuf> {
    let base = if game.is_dir() {
        // The folder with the programs can be chosen as well.
        let folder = if is_game_folder(game) { game } else { game.parent()? };
        folder.join("update")
    } else {
        game.with_extension("update")
    };
    if is_game_folder(&base) {
        return Some(base);
    }
    let named = |k: &&str| {
        let mut name = base.clone().into_os_string();
        name.push(format!(".{k}"));
        PathBuf::from(name)
    };
    let beside = KINDS.iter().map(named).find(|p| p.is_file());
    // A folder with the file in it, as it was downloaded or dumped.
    beside.or_else(|| {
        let files = std::fs::read_dir(&base).ok()?.flatten().map(|e| e.path());
        let mut files: Vec<_> = files.filter(|p| p.extension().is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)))).collect();
        files.sort();
        files.into_iter().next()
    })
}

/// The game as the update makes it.
pub fn apply(game: Package, path: &Path) -> Result<Package, PackageError> {
    let update = if path.is_dir() { open_folder(path)? } else { open(path)? };
    let data = match (&update.patch, update.data) {
        (Some(patch), _) => {
            let old = game.section.as_ref();
            Some(patch.apply(old.ok_or(PackageError::Damaged(
                "this update only has what changed, and needs the game as an NSP, XCI or NCA file. \
                 For a game folder, extract the update together with the game",
            ))?)?)
        }
        // Whole data, or an update that only has new programs.
        (None, Some(data)) => Some(data),
        (None, None) => game.data,
    };
    Ok(Package { programs: update.programs, data, section: None, patch: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, name: &str, bytes: &[u8]) -> Piece {
        let path = root.join(name);
        std::fs::write(&path, bytes).unwrap();
        Piece::open(&path).unwrap()
    }

    #[test]
    fn changed_parts_replace_old_ones() {
        let root = std::env::temp_dir().join(format!("renegade-update-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // Hashes, then the files.
        let old = [&[0xaa; 0x20][..], &0x50u64.to_le_bytes(), b"old one.", b"old two."].concat();
        let old = write(&root, "old", &old);
        let mut table = vec![0u8; 0x8000];
        let mut put = |at: usize, bytes: &[u8]| table[at..at + bytes.len()].copy_from_slice(bytes);
        put(4, &1u32.to_le_bytes());
        put(8, &0x40u64.to_le_bytes());
        put(0x4004, &3u32.to_le_bytes());
        // Everything as before, but with new text in the middle and the last part moved behind it.
        for (i, (start, place, changed)) in [(0u64, 0u64, 0u32), (0x28, 0, 1), (0x38, 0x30, 0)].into_iter().enumerate() {
            let entry = [&start.to_le_bytes()[..], &place.to_le_bytes(), &changed.to_le_bytes()].concat();
            put(0x4010 + i * 0x14, &entry);
        }
        let section = write(&root, "new", &[&b"the new text is."[..], &table].concat());
        let mut info = vec![0; 0x200];
        for (at, v) in [(0x90, 0x20u64), (0x98, 0x20), (0x100, 0x10), (0x108, 0x8000)] {
            info[at..at + 8].copy_from_slice(&v.to_le_bytes());
        }
        assert!(Patch::new(&section, &info).unwrap().is_none());
        info[0x110..0x114].copy_from_slice(b"BKTR");
        let data = Patch::new(&section, &info).unwrap().unwrap().apply(&old).unwrap();
        let mut all = vec![0; data.size() as usize];
        data.read(0, &mut all).unwrap();
        assert_eq!(&all[8..], b"the new text is.old two.");
        // Something else in place of the list.
        info[0x100] = 0;
        assert!(Patch::new(&section, &info).is_err());
        drop((data, old, section));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn updates_are_found_beside_games() {
        let root = std::env::temp_dir().join(format!("renegade-beside-{}", std::process::id()));
        for folder in ["game/exefs", "game/update/exefs", "other"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in ["game/exefs/main.npdm", "game/update/exefs/main.npdm", "a.nsp", "a.update.nca", "b.nsp"] {
            std::fs::write(root.join(file), b"META").unwrap();
        }
        assert_eq!(find(&root.join("game")), Some(root.join("game/update")));
        assert_eq!(find(&root.join("game/exefs")), Some(root.join("game/update")));
        assert_eq!(find(&root.join("a.nsp")), Some(root.join("a.update.nca")));
        assert_eq!(find(&root.join("b.nsp")), None);
        assert!(is_update(&root.join("a.update.nca")) && is_update(&root.join("game/update")));
        assert!(!is_update(&root.join("a.nsp")) && !is_update(&root.join("updates")));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
