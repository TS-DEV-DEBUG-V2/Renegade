// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/imports.rs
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

//! Bringing saves along: from other emulators on this computer, from folders, and from files that were downloaded.

mod pack;
mod ryujinx;
mod shape;
mod yuzu;
pub(crate) mod zip;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{backups, data};

pub use pack::pack;

/// A save that somebody already has.
#[derive(Clone, PartialEq, Debug)]
pub struct Found {
    /// Which emulator it is from.
    pub from: &'static str,
    pub folder: PathBuf,
    pub files: usize,
    pub bytes: u64,
    pub changed: SystemTime,
}

impl Found {
    /// Looks at a folder. Empty ones have nothing to bring.
    fn at(from: &'static str, folder: PathBuf) -> Option<Found> {
        let (mut files, mut bytes, mut changed) = (0, 0, SystemTime::UNIX_EPOCH);
        for name in backups::list(&folder).ok()? {
            let about = fs::metadata(folder.join(name)).ok()?;
            (files, bytes) = (files + 1, bytes + about.len());
            changed = changed.max(about.modified().unwrap_or(changed));
        }
        (files != 0).then_some(Found { from, folder, files, bytes, changed })
    }
}

/// Where a program's saves are in Renegade.
pub fn place(program: u64) -> PathBuf {
    data::saves().join(format!("{program:016x}"))
}

/// Saves of a program from other emulators, the newest first.
pub fn find(program: u64) -> Vec<Found> {
    let mut all = ryujinx::find(program);
    all.extend(yuzu::find(program));
    all.sort_by_key(|f| std::cmp::Reverse(f.changed));
    all
}

/// Puts a folder, a ZIP file or a single file in place of a program's save. What was there before is in the backups.
/// Returns how many files there are now.
pub fn bring(program: u64, from: &Path) -> io::Result<usize> {
    let (to, copies) = (place(program), data::backups().join(format!("{program:016x}")));
    bring_to(program, from, &to, &copies)
}

/// Brings a save, and tells the user what came of it.
pub fn told(program: u64, from: &Path) -> String {
    match bring(program, from) {
        Ok(count) => {
            renegadelog::info!(Files, "Brought a save with {count} files for {program:016x} from \"{}\"", from.display());
            "The save is ready. The one before is in the copies.".into()
        }
        Err(error) => format!("The save cannot be used: {error}"),
    }
}

fn bring_to(program: u64, from: &Path, to: &Path, copies: &Path) -> io::Result<usize> {
    let beside = |end: &str| to.with_file_name(format!("{program:016x}.{end}"));
    let (opened, new, old) = (beside("opened"), beside("part"), beside("old"));
    for left in [&opened, &new] {
        remove(left)?;
    }
    if old.exists() {
        // Something went wrong in the middle of the last time.
        if to.exists() { remove(&old)? } else { fs::rename(&old, to)? }
    }
    let result = (|| {
        let folder = if from.is_dir() {
            from.to_path_buf()
        } else {
            open(from, &opened)?;
            opened.clone()
        };
        let folder = shape::save_in(&folder, program, to);
        let mut count = 0;
        for name in backups::list(&folder)?.iter().filter(|n| !shape::is_extra(n)) {
            let to = new.join(name);
            fs::create_dir_all(to.parent().unwrap_or(&new))?;
            fs::copy(folder.join(name), to)?;
            count += 1;
        }
        if count == 0 {
            return Err(io::Error::other("there is no save inside"));
        }
        // Only now, when everything new is there, the old one goes.
        backups::keep(to, copies)?;
        if to.exists() {
            fs::rename(to, &old)?;
        }
        fs::rename(&new, to)?;
        remove(&old)?;
        Ok(count)
    })();
    remove(&opened)?;
    remove(&new)?;
    result
}

fn remove(folder: &Path) -> io::Result<()> {
    if folder.exists() { fs::remove_dir_all(folder) } else { Ok(()) }
}

/// Puts what is in a file into a folder.
fn open(file: &Path, to: &Path) -> io::Result<()> {
    let bytes = fs::read(file)?;
    if zip::is_zip(&bytes) {
        return zip::unpack(&bytes, to);
    }
    if bytes.starts_with(b"Rar!") || bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        return Err(io::Error::other("only ZIP archives can be opened. Unpack it first, and choose the folder"));
    }
    // The save itself, like the "main" of many games.
    fs::create_dir_all(to)?;
    fs::write(to.join(file.file_name().unwrap_or_default()), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(at: PathBuf, text: &str) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }

    #[test]
    fn saves_come_from_folders_files_and_archives() {
        const PROGRAM: u64 = 0x0100_8f60_08c5_e000;
        let root = std::env::temp_dir().join(format!("renegade-imports-{}", std::process::id()));
        let (to, copies) = (root.join("saves/01008f6008c5e000"), root.join("copies"));
        let read = |name: &str| fs::read_to_string(to.join(name)).unwrap();
        write(to.join("main"), "old");
        // What people put on the internet has a folder or two around it.
        write(root.join("a/Violet Save/ff/main"), "first");
        write(root.join("a/Violet Save/ff/backup"), "first");
        assert_eq!(bring_to(PROGRAM, &root.join("a"), &to, &copies).unwrap(), 2);
        assert_eq!(read("main"), "first");
        let kept = fs::read_dir(&copies).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read_to_string(kept.join("main")).unwrap(), "old");
        // The whole folder of another emulator, with other games.
        write(root.join("nand/user/save/0/12/01008F6008C5E000/main"), "second");
        write(root.join("nand/user/save/0/12/0100000000010000/main"), "another game");
        assert_eq!(bring_to(PROGRAM, &root.join("nand"), &to, &copies).unwrap(), 1);
        assert_eq!(read("main"), "second");
        assert!(!to.join("backup").exists(), "nothing of the old one is left");
        // An archive, and one file.
        pack(&root.join("a"), &root.join("a.zip")).unwrap();
        assert_eq!(bring_to(PROGRAM, &root.join("a.zip"), &to, &copies).unwrap(), 2);
        assert_eq!(read("backup"), "first");
        write(root.join("main"), "alone");
        assert_eq!(bring_to(PROGRAM, &root.join("main"), &to, &copies).unwrap(), 1);
        assert_eq!(read("main"), "alone");
        // Nothing useful leaves everything as it was.
        fs::create_dir_all(root.join("empty")).unwrap();
        assert!(bring_to(PROGRAM, &root.join("empty"), &to, &copies).is_err());
        assert_eq!(read("main"), "alone");
        assert_eq!(fs::read_dir(root.join("saves")).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
