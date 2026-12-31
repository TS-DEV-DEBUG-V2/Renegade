// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/mods.rs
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

//! Mods: folders with files that replace or add to those of a game, and patches of its programs. They look as they do for
//! consoles, so that mods that are made for these work: `romfs` has files of the data, and `exefs` has whole programs or
//! patches, which are named after the build that they are for.

mod ips;
mod pchtxt;
mod programs;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::data::{New, Piece};
pub use programs::Patches;

/// One mod of a game.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mod {
    pub name: String,
    pub folder: PathBuf,
    pub is_on: bool,
    pub has_data: bool,
    pub has_programs: bool,
}

/// The names of mods that are turned off, one on each line.
const OFF: &str = "off.txt";
/// The name of a mod whose folders lie directly in that of the game.
pub const UNNAMED: &str = "Without a name";

fn off(folder: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(folder.join(OFF)).unwrap_or_default();
    text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// The mods in the folder of a game, in the order in which they are used.
pub fn find(folder: &Path) -> Vec<Mod> {
    let off = off(folder);
    let look = |name: String, folder: PathBuf| {
        let has = |part: &str| folder.join(part).is_dir();
        let (has_data, has_programs) = (has("romfs"), has("exefs"));
        let is_on = !off.contains(&name);
        (has_data || has_programs).then_some(Mod { name, folder, is_on, has_data, has_programs })
    };
    let inner = fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.path().is_dir());
    let mut found: Vec<Mod> = inner.filter_map(|e| look(e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    found.sort_by_key(|m| m.name.to_lowercase());
    look(UNNAMED.into(), folder.to_path_buf()).into_iter().chain(found).collect()
}

/// Turns a mod on or off, from the next start of the game on.
pub fn set(folder: &Path, name: &str, is_on: bool) -> io::Result<()> {
    let mut all = off(folder);
    if is_on {
        all.remove(name);
    } else {
        all.insert(name.to_string());
    }
    fs::write(folder.join(OFF), all.into_iter().map(|n| n + "\n").collect::<String>())
}

impl Mod {
    /// All files of the data.
    pub fn data(&self) -> io::Result<Vec<New>> {
        let mut found = Vec::new();
        let mut open = vec![(self.folder.join("romfs"), String::new())];
        while let Some((folder, path)) = open.pop() {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let place = format!("{path}{}", entry.file_name().to_string_lossy());
                let info = entry.metadata()?;
                if info.is_dir() {
                    open.push((entry.path(), place + "/"));
                } else if info.is_file() {
                    found.push((place, entry.path(), info.len()));
                }
            }
        }
        found.sort();
        Ok(found)
    }

    /// Replaces or adds whole programs, and returns the names of those.
    pub fn replace(&self, programs: &mut Vec<(String, Piece)>) -> io::Result<Vec<String>> {
        let mut done = Vec::new();
        for name in programs::names() {
            let file = self.folder.join("exefs").join(&name);
            // An empty file with this name takes a program away.
            let is_gone = file.with_extension("stub").is_file() && name != "main.npdm";
            if !file.is_file() && !is_gone {
                continue;
            }
            let new = if is_gone { None } else { Some((name.clone(), Piece::open(&file)?)) };
            programs.retain(|p| p.0 != name);
            programs.extend(new);
            done.push(name);
        }
        Ok(done)
    }

    /// The patches of programs.
    pub fn patches(&self) -> io::Result<Patches> {
        Patches::read(&self.folder.join("exefs"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_are_found_and_turned_off() {
        let root = std::env::temp_dir().join(format!("renegade-mods-{}", std::process::id()));
        for folder in ["B/romfs/x", "a/exefs", "nothing", "romfs"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(root.join("B/romfs/x/file"), "12345").unwrap();
        fs::write(root.join("a/exefs/main"), "new").unwrap();
        fs::write(root.join("a/exefs/subsdk1.stub"), "").unwrap();
        let names = |all: &[Mod]| all.iter().map(|m| (m.name.clone(), m.is_on)).collect::<Vec<_>>();
        let on = |name: &str| (name.to_string(), true);
        let all = find(&root);
        assert_eq!(names(&all), [on(UNNAMED), on("a"), on("B")]);
        assert_eq!(all[2].data().unwrap(), [("x/file".to_string(), root.join("B/romfs/x/file"), 5)]);
        let old = Piece::open(&root.join("a/exefs/main")).unwrap();
        let mut programs = vec![("subsdk1".to_string(), old.clone()), ("sdk".to_string(), old)];
        assert_eq!(all[1].replace(&mut programs).unwrap(), ["main", "subsdk1"]);
        assert_eq!(programs.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["sdk", "main"]);
        set(&root, "a", false).unwrap();
        assert!(!find(&root)[1].is_on);
        set(&root, "a", true).unwrap();
        assert!(find(&root)[1].is_on);
        assert!(find(&root.join("not there")).is_empty());
        drop(programs);
        fs::remove_dir_all(&root).unwrap();
    }
}
