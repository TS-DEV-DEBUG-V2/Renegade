// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/imports/ryujinx.rs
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

//! Saves of Ryujinx, and of Ryubing, which goes on with it and uses the same folder.

use std::fs;
use std::path::{Path, PathBuf};

use super::Found;

const NAME: &str = "Ryujinx / Ryubing";
/// Of a user, and of the whole console.
const KINDS: [u8; 2] = [1, 3];

fn folders() -> Vec<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || set("HOME").unwrap_or_default();
    let base = if cfg!(windows) {
        set("APPDATA")
    } else if cfg!(target_os = "macos") {
        Some(home().join("Library/Application Support"))
    } else {
        Some(set("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config")))
    };
    base.into_iter().flat_map(|b| ["Ryujinx", "Ryubing"].map(|name| b.join(name))).collect()
}

pub fn find(program: u64) -> Vec<Found> {
    folders().iter().flat_map(|folder| find_in(folder, program)).collect()
}

/// Saves have numbers there, and a file beside each one tells what it belongs to.
pub fn find_in(folder: &Path, program: u64) -> Vec<Found> {
    let saves = fs::read_dir(folder.join("bis/user/save")).into_iter().flatten().flatten();
    let is_it = |save: &Path| {
        ["ExtraData0", "ExtraData1"].iter().filter_map(|name| fs::read(save.join(name)).ok()).any(|about| belongs(&about, program))
    };
    saves.map(|e| e.path()).filter(|s| is_it(s)).filter_map(|s| Found::at(NAME, latest(&s)?)).collect()
}

fn belongs(about: &[u8], program: u64) -> bool {
    about.get(..8) == Some(&program.to_le_bytes()) && about.get(32).is_some_and(|kind| KINDS.contains(kind))
}

/// The folder with what was saved completely. The other one is what is being written.
pub fn latest(save: &Path) -> Option<PathBuf> {
    let has_files = |folder: &PathBuf| crate::backups::list(folder).is_ok_and(|f| !f.is_empty());
    ["0", "1"].map(|name| save.join(name)).into_iter().find(has_files)
}

#[test]
fn saves_are_found_by_what_is_written_beside_them() {
    let root = std::env::temp_dir().join(format!("renegade-ryujinx-{}", std::process::id()));
    for (number, program, kind, side) in [("01", 7u64, 1, "0"), ("02", 8, 1, "0"), ("03", 7, 0, "0"), ("04", 7, 3, "1")] {
        let save = root.join("bis/user/save").join(number);
        fs::create_dir_all(save.join("0")).unwrap();
        fs::create_dir_all(save.join("1")).unwrap();
        fs::write(save.join(side).join("main"), number).unwrap();
        let mut about = [0; 0x200];
        about[..8].copy_from_slice(&program.to_le_bytes());
        about[32] = kind;
        fs::write(save.join("ExtraData0"), about).unwrap();
    }
    let mut found: Vec<_> = find_in(&root, 7).iter().map(|f| fs::read_to_string(f.folder.join("main")).unwrap()).collect();
    found.sort();
    assert_eq!(found, ["01", "04"]);
    fs::remove_dir_all(root).unwrap();
}
