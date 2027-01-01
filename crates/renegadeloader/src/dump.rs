// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/dump.rs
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

//! Whole packages that were unpacked: a folder for each content, which has its number as the name. One of them has the
//! programs and the data, and another the names and pictures that consoles show.

use std::fs;
use std::path::{Path, PathBuf};

use crate::package::is_plain_game;
use crate::{addon, update, Title};

/// The names and versions of a program, as a file.
const CONTROL: &str = "control.nacp";
/// Where the files of a content are inside of its folder.
const PARTS: [&str; 5] = ["", "0", "romfs", "control", "control/romfs"];

/// Whether a name is the number of a content.
fn is_number(path: &Path) -> bool {
    const DIGITS: usize = 32;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.split('.').next().unwrap_or_default();
    name.len() == DIGITS && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The folders in a folder, in the same order each time.
pub(crate) fn folders(path: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    found.sort();
    found
}

/// The folder with `control.nacp` that belongs to a content.
fn control_in(folder: &Path) -> Option<PathBuf> {
    PARTS.iter().map(|part| folder.join(part)).find(|f| f.join(CONTROL).is_file())
}

/// The content with the programs in an unpacked package. Other folders with a game in one below, such as one for all
/// games, are none.
pub(crate) fn game_in(package: &Path) -> Option<PathBuf> {
    let all = folders(package);
    let is_game = |f: &&PathBuf| is_plain_game(f) && !update::is_update(f) && !addon::is_add_on(f);
    let game = all.iter().find(|f| is_number(f) && is_game(f));
    game.or_else(|| all.iter().find(is_game).filter(|g| all.iter().any(|f| f != *g && control_in(f).is_some()))).cloned()
}

/// The unpacked package that a content with programs belongs to.
pub fn package_of(game: &Path) -> Option<&Path> {
    game.parent().filter(|p| !is_plain_game(p) && game_in(p).is_some_and(|g| g == game))
}

/// What a folder with a game tells about it.
pub struct Shown {
    pub title: Option<Title>,
    /// A JPEG file.
    pub icon: Option<Vec<u8>>,
}

/// The name and the picture of a game in a folder, if they were unpacked too.
pub fn shown(game: &Path) -> Option<Shown> {
    let beside = || folders(game).into_iter().find_map(|f| control_in(&f));
    let folder = control_in(game).or_else(beside)?;
    let title = fs::read(folder.join(CONTROL)).ok().and_then(|c| crate::title_in(&c));
    let entries = fs::read_dir(&folder).into_iter().flatten().flatten().map(|e| e.path());
    let is_icon = |p: &PathBuf| p.file_name().unwrap_or_default().to_string_lossy().starts_with("icon_");
    let mut icons: Vec<_> = entries.filter(is_icon).collect();
    // The first title is the American one, so this picture fits it.
    icons.sort_by_key(|p| (!p.to_string_lossy().contains("AmericanEnglish"), p.clone()));
    let icon = icons.iter().filter_map(|p| fs::read(p).ok()).find(|i| i.starts_with(&[0xff, 0xd8]));
    Some(Shown { title, icon })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{is_game_folder, open_folder};

    #[test]
    fn unpacked_packages_are_one_game() {
        let root = std::env::temp_dir().join(format!("renegade-dump-{}", std::process::id()));
        let (package, plain) = (root.join("Some Game"), root.join("Plain"));
        let (game, control) = (package.join("0f".repeat(16)), package.join("d6".repeat(16)).join("0"));
        for folder in [&game, &plain] {
            fs::create_dir_all(folder.join("0")).unwrap();
            fs::create_dir_all(folder.join("1")).unwrap();
            fs::write(folder.join("0/main.npdm"), b"META").unwrap();
            fs::write(folder.join("1/file"), b"data").unwrap();
        }
        fs::create_dir_all(&control).unwrap();
        let mut nacp = vec![0; 0x4000];
        // Only the second language has a name.
        nacp[0x300..0x309].copy_from_slice(b"Some Game");
        nacp[0x500..0x506].copy_from_slice(b"Author");
        nacp[0x3060..0x3065].copy_from_slice(b"1.2.0");
        fs::write(control.join(CONTROL), nacp).unwrap();
        fs::write(control.join("icon_Dutch.dat"), [0xff, 0xd8, 1]).unwrap();
        fs::write(control.join("icon_AmericanEnglish.dat"), [0xff, 0xd8, 2]).unwrap();

        assert!(is_game_folder(&package) && is_game_folder(&game) && !is_game_folder(&root));
        assert!(open_folder(&package).unwrap().data.is_some());
        assert_eq!(package_of(&game), Some(package.as_path()));
        assert_eq!(package_of(&plain), None);
        let shown = shown(&package).unwrap();
        let title = shown.title.unwrap();
        assert_eq!((title.name.as_str(), title.author.as_str(), title.version.as_str()), ("Some Game", "Author", "1.2.0"));
        assert_eq!(shown.icon.unwrap(), [0xff, 0xd8, 2]);
        assert!(super::shown(&plain).is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
