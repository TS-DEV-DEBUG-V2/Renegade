// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/imports/shape.rs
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

//! Finding the save in what somebody chose. Downloads have folders around it, and tools add files of their own.

use std::fs;
use std::path::{Path, PathBuf};

use super::ryujinx;

/// What systems and tools leave behind, which is no part of a save.
const EXTRAS: [&str; 6] = [".ds_store", "desktop.ini", "thumbs.db", ".nx_save_meta.bin", "__macosx", ".git"];

/// Whether some part of a path is only an extra.
pub fn is_extra(path: &Path) -> bool {
    path.components().any(|c| EXTRAS.contains(&c.as_os_str().to_string_lossy().to_lowercase().as_str()))
}

/// Folders and whether there are files.
fn look(folder: &Path) -> (Vec<PathBuf>, bool) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let entries: Vec<_> = entries.filter(|p| !is_extra(Path::new(p.file_name().unwrap_or_default()))).collect();
    let has_files = entries.iter().any(|p| p.is_file());
    (entries.into_iter().filter(|p| p.is_dir() && !p.is_symlink()).collect(), has_files)
}

/// The folder for the program, somewhere inside.
fn named(folder: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    const DEEPEST: usize = 8;
    let is_it = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name));
    if is_it(folder) {
        return Some(folder.to_path_buf());
    }
    if depth == DEEPEST {
        return None;
    }
    look(folder).0.iter().find_map(|f| named(f, name, depth + 1))
}

/// The folder whose files are the save. `now` is the save that is there already.
pub fn save_in(folder: &Path, program: u64, now: &Path) -> PathBuf {
    if let Some(newest) = ryujinx::find_in(folder, program).into_iter().max_by_key(|f| f.changed) {
        return newest.folder;
    }
    let mut at = named(folder, &format!("{program:016x}"), 0).unwrap_or(folder.to_path_buf());
    loop {
        if at.join("ExtraData0").is_file() {
            return ryujinx::latest(&at).unwrap_or(at);
        }
        let (mut inside, has_files) = look(&at);
        // Some saves have only a folder themselves, and it has to stay.
        let is_part = |f: &PathBuf| f.file_name().is_some_and(|n| now.join(n).is_dir());
        if has_files || inside.len() != 1 || is_part(&inside[0]) {
            return at;
        }
        at = inside.remove(0);
    }
}

#[test]
fn folders_that_belong_to_the_save_stay() {
    let root = std::env::temp_dir().join(format!("renegade-shape-{}", std::process::id()));
    let (from, now) = (root.join("from"), root.join("now"));
    fs::create_dir_all(from.join("Download/state")).unwrap();
    fs::create_dir_all(from.join("__MACOSX")).unwrap();
    fs::write(from.join("Download/state/1"), "1").unwrap();
    assert_eq!(save_in(&from, 1, &now), from.join("Download/state"));
    fs::create_dir_all(now.join("state")).unwrap();
    assert_eq!(save_in(&from, 1, &now), from.join("Download"));
    fs::remove_dir_all(root).unwrap();
}
