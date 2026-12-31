// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/cheats.rs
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

//! The cheats that someone has for a game. They are in the folder of its mods, in files that are named after the build of the
//! program, as for consoles. None of them does anything until it is turned on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{fs, io};

use renegadekernel::Cheat;

/// The names of cheats that are turned on, one on each line.
const ON: &str = "on.txt";

/// One cheat as the list shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Listed {
    pub name: String,
    pub is_on: bool,
}

/// Where the cheats of a game are, by the folder of its mods.
pub fn folder(mods: &Path) -> PathBuf {
    mods.join("cheats")
}

fn on(mods: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(folder(mods).join(ON)).unwrap_or_default();
    text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// The files by the builds that they are for: those of the game itself, and those that come with mods that are turned on.
fn files(mods: &Path) -> Vec<(String, PathBuf)> {
    let others = renegadeloader::mods::find(mods).into_iter().filter(|m| m.is_on).map(|m| m.folder.join("cheats"));
    let all: BTreeSet<PathBuf> = others.chain([folder(mods)]).collect();
    let files = all.iter().flat_map(|f| fs::read_dir(f).into_iter().flatten().flatten()).map(|e| e.path());
    let build = |file: PathBuf| {
        let name = file.file_stem()?.to_str()?.to_lowercase();
        let is_build = name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit());
        (is_build && file.extension()?.eq_ignore_ascii_case("txt")).then_some((name, file))
    };
    let mut files: Vec<_> = files.filter_map(build).collect();
    files.sort();
    files
}

/// All cheats that there are, for any build.
pub fn list(mods: &Path) -> Vec<Listed> {
    let on = on(mods);
    let mut all = BTreeMap::new();
    for (_, file) in files(mods) {
        let text = fs::read(&file).unwrap_or_default();
        let (cheats, _) = renegadekernel::read_cheats(&String::from_utf8_lossy(&text));
        all.extend(cheats.into_iter().filter(|c| !c.is_always).map(|c| (c.name.clone(), on.contains(&c.name))));
    }
    all.into_iter().map(|(name, is_on)| Listed { name, is_on }).collect()
}

/// Turns a cheat on or off, from the next start of the game on.
pub fn set(mods: &Path, name: &str, is_on: bool) -> io::Result<()> {
    let mut all = on(mods);
    if is_on {
        all.insert(name.to_string());
    } else {
        all.remove(name);
    }
    fs::create_dir_all(folder(mods))?;
    fs::write(folder(mods).join(ON), all.into_iter().map(|n| n + "\n").collect::<String>())
}

/// The cheats that are turned on and made for this build.
pub fn of(mods: &Path, build: &[u8]) -> Vec<Cheat> {
    let build: String = build.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let on = on(mods);
    if on.is_empty() {
        return Vec::new();
    }
    let mut chosen = Vec::new();
    for (_, file) in files(mods).into_iter().filter(|f| f.0 == build) {
        let text = match fs::read(&file) {
            Ok(text) => text,
            Err(error) => {
                renegadelog::warn!(Loader, "The cheats in {} cannot be read: {error}", file.display());
                continue;
            }
        };
        let (cheats, wrong) = renegadekernel::read_cheats(&String::from_utf8_lossy(&text));
        wrong.iter().for_each(|w| renegadelog::warn!(Loader, "A cheat cannot be used: {w}"));
        chosen.extend(cheats.into_iter().filter(|c| c.is_always || on.contains(&c.name)));
    }
    if chosen.iter().all(|c| c.is_always) {
        renegadelog::warn!(Loader, "None of the cheats that are turned on is for build {build}");
        return Vec::new();
    }
    chosen.iter().for_each(|c| renegadelog::info!(Loader, "With the cheat \"{}\"", c.name));
    chosen
}

#[test]
fn only_what_is_turned_on_is_used() {
    let mods = std::env::temp_dir().join(format!("renegade-cheats-{}", std::process::id()));
    fs::create_dir_all(folder(&mods)).unwrap();
    fs::write(folder(&mods).join("0123456789ABCDEF.txt"), "{All}\n04000000 00000008 00000001\n[One]\n04000000 00000000 00000001\n[Two]\n04000000 00000004 00000001").unwrap();
    fs::write(folder(&mods).join("notes.txt"), "[Three]\n04000000 00000000 00000001").unwrap();
    let build = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x11];
    assert_eq!(of(&mods, &build).len(), 0);
    set(&mods, "One", true).unwrap();
    let names: Vec<_> = list(&mods).into_iter().map(|c| (c.name, c.is_on)).collect();
    assert_eq!(names, [("One".to_string(), true), ("Two".to_string(), false)]);
    let chosen: Vec<_> = of(&mods, &build).into_iter().map(|c| c.name).collect();
    assert_eq!(chosen, ["All", "One"]);
    assert_eq!(of(&mods, &[0; 32]).len(), 0);
    set(&mods, "One", false).unwrap();
    assert_eq!(of(&mods, &build).len(), 0);
    fs::remove_dir_all(&mods).unwrap();
}
