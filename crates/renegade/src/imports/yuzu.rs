// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/imports/yuzu.rs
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

//! Saves of Yuzu and of what came after it. All of them keep saves in the same way, each in a folder of its own.

use std::fs;
use std::path::{Path, PathBuf};

use super::Found;

/// The names of the folders, and what people call them.
const ALL: [(&str, &str); 5] =
    [("yuzu", "Yuzu"), ("eden", "Eden"), ("citron", "Citron"), ("suyu", "Suyu"), ("sudachi", "Sudachi")];

/// The folder with everything, and the one with the settings.
fn folders(name: &str) -> Option<(PathBuf, PathBuf)> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        let folder = set("APPDATA")?.join(name);
        return Some((folder.clone(), folder.join("config")));
    }
    let home = set("HOME").unwrap_or_default();
    let data = set("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
    let settings = set("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
    Some((data.join(name), settings.join(name)))
}

/// Where the settings say that the memory of the console is, if somebody moved it.
fn moved(settings: &str) -> Option<PathBuf> {
    let line = settings.lines().find_map(|l| l.trim().strip_prefix("nand_directory="))?;
    let path = line.trim().trim_matches('"').replace("\\\\", "/");
    (!path.is_empty()).then(|| path.into())
}

pub fn find(program: u64) -> Vec<Found> {
    let mut found = Vec::new();
    for (folder, name) in ALL {
        let Some((data, settings)) = folders(folder) else { continue };
        let mut places = vec![data.join("nand")];
        places.extend(fs::read_to_string(settings.join("qt-config.ini")).ok().and_then(|s| moved(&s)));
        places.iter_mut().for_each(|p| *p = p.canonicalize().unwrap_or(std::mem::take(p)));
        places.dedup();
        found.extend(places.iter().flat_map(|nand| find_in(name, nand, program)));
    }
    found
}

/// For each user there is a folder with one for each program.
fn find_in(name: &'static str, nand: &Path, program: u64) -> Vec<Found> {
    let inside = |folder: PathBuf| fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let users = inside(nand.join("user/save")).flat_map(inside);
    users.filter_map(|user| Found::at(name, user.join(format!("{program:016X}")))).collect()
}

#[test]
fn every_user_has_saves() {
    let root = std::env::temp_dir().join(format!("renegade-yuzu-{}", std::process::id()));
    for (user, program) in [("AA", "010015100B514000"), ("BB", "010015100B514000"), ("AA", "0100000000010000")] {
        let folder = root.join("user/save/0000000000000000").join(user).join(program);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("main"), user).unwrap();
    }
    fs::create_dir_all(root.join("user/save/0000000000000000/CC/010015100B514000")).unwrap();
    assert_eq!(find_in("Yuzu", &root, 0x0100_1510_0b51_4000).len(), 2, "an empty one does not count");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_moved_memory_is_found_in_the_settings() {
    let settings = "[Data%20Storage]\nnand_directory\\default=false\nnand_directory=D:/Games/nand/\nother=1";
    assert_eq!(moved(settings), Some("D:/Games/nand/".into()));
    assert_eq!(moved("nand_directory=\n"), None);
}
