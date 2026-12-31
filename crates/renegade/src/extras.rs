// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/extras.rs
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

//! Updates and add-ons of games. Those next to a game are found on their own, and others can be anywhere: they often are
//! gigabytes large, so they stay where they are, and only their places are kept.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use renegadeloader::package::{self, PackageError};
use renegadeloader::{addon, update};
use serde::{Deserialize, Serialize};

use crate::{data, library};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Update,
    AddOn,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Place {
    kind: Kind,
    path: PathBuf,
}

/// What is kept for a game.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    files: Vec<Place>,
    off: Vec<PathBuf>,
}

/// One of them, as it is shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Extra {
    pub kind: Kind,
    pub path: PathBuf,
    pub is_on: bool,
    /// It was found next to the game, and not chosen.
    pub is_beside: bool,
    pub is_there: bool,
}

/// The ones of a game, by the number of its program.
pub struct Extras {
    file: PathBuf,
    kept: Kept,
}

impl Extras {
    pub fn of(program: u64) -> Extras {
        Extras::open(data::folder().join("extras").join(format!("{program:016x}.json")))
    }

    fn open(file: PathBuf) -> Extras {
        let kept = fs::read(&file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        Extras { file, kept }
    }

    fn save(&self) -> io::Result<()> {
        fs::create_dir_all(self.file.parent().unwrap_or(Path::new(".")))?;
        fs::write(&self.file, serde_json::to_vec_pretty(&self.kept)?)
    }

    /// All of them, updates first. Only one update can be used, which is the last one that was chosen.
    pub fn all(&self, game: &Path) -> Vec<Extra> {
        let beside = update::find(game).map(|p| (Kind::Update, p)).into_iter();
        let beside: Vec<_> = beside.chain(addon::find(game).into_iter().map(|p| (Kind::AddOn, p))).collect();
        let is_new = |p: &&Place| beside.iter().all(|b| b.1 != p.path);
        let chosen = self.kept.files.iter().filter(is_new).map(|p| (p.kind, p.path.clone(), false));
        let mut all: Vec<Extra> = (beside.iter().cloned().map(|(kind, path)| (kind, path, true)))
            .chain(chosen)
            .map(|(kind, path, is_beside)| Extra { kind, is_on: !self.kept.off.contains(&path), is_beside, is_there: path.exists(), path })
            .collect();
        all.sort_by_key(|e| e.kind == Kind::AddOn);
        let used = all.iter().rposition(|e| e.kind == Kind::Update && e.is_on && e.is_there);
        all.iter_mut().enumerate().filter(|(i, e)| e.kind == Kind::Update && Some(*i) != used).for_each(|(_, e)| e.is_on = false);
        all
    }

    /// The update that a game starts with.
    pub fn update(&self, game: &Path) -> Option<PathBuf> {
        self.all(game).into_iter().find(|e| e.kind == Kind::Update && e.is_on).map(|e| e.path)
    }

    pub fn add_ons(&self, game: &Path) -> Vec<PathBuf> {
        self.all(game).into_iter().filter(|e| e.kind == Kind::AddOn && e.is_on && e.is_there).map(|e| e.path).collect()
    }

    /// Counts from the next start of the game on.
    pub fn set(&mut self, game: &Path, one: &Extra, is_on: bool) -> io::Result<()> {
        if is_on && one.kind == Kind::Update {
            // It takes the place of the one before.
            let others = self.all(game).into_iter().filter(|e| e.kind == Kind::Update).map(|e| e.path);
            self.kept.off.extend(others);
        }
        self.kept.off.retain(|p| *p != one.path);
        if !is_on {
            self.kept.off.push(one.path.clone());
        }
        self.kept.off.sort();
        self.kept.off.dedup();
        self.save()
    }

    /// The file itself stays where it is.
    pub fn forget(&mut self, path: &Path) -> io::Result<()> {
        self.kept.files.retain(|p| p.path != path);
        self.kept.off.retain(|p| p != path);
        self.save()
    }

    fn add(&mut self, kind: Kind, path: &Path) -> io::Result<()> {
        if kind == Kind::Update {
            let others = self.kept.files.iter().filter(|p| p.kind == Kind::Update).map(|p| p.path.clone());
            self.kept.off.extend(others.collect::<Vec<_>>());
        }
        self.kept.files.retain(|p| p.path != path);
        self.kept.off.retain(|p| p != path);
        self.kept.files.push(Place { kind, path: path.to_path_buf() });
        self.save()
    }
}

/// Whether the number of an add-on is one of those that a game has for them.
fn belongs(add_on: u64, program: u64) -> bool {
    const MOST: u64 = 0x1000;
    add_on & !(MOST - 1) == program + MOST
}

/// What a file or folder has for a game, or why it cannot be used.
fn look(program: u64, path: &Path) -> Result<Kind, String> {
    let told = |error: PackageError| match error {
        PackageError::Encrypted => "it is still encrypted. Renegade only opens what is already decrypted".to_string(),
        error => error.to_string(),
    };
    let add_ons = addon::open(path);
    if let Err(PackageError::Encrypted) = &add_ons {
        return Err(told(PackageError::Encrypted));
    }
    if let Some(first) = add_ons.ok().filter(|a| !a.is_empty()) {
        return match first.iter().any(|a| belongs(a.id, program)) {
            true => Ok(Kind::AddOn),
            false => Err("it is an add-on for another game".into()),
        };
    }
    let package = if path.is_dir() { package::open_folder(path) } else { package::open(path) }.map_err(told)?;
    if library::id_of(path) != Some(program) {
        return Err("it belongs to another game".into());
    }
    // Extracted folders do not say what they are.
    if !path.is_dir() && !package.is_update() && package.data.is_some() {
        return Err("it is a whole game, and not an update".into());
    }
    Ok(Kind::Update)
}

/// Adds what someone chose, and tells the user what came of it.
pub fn told(program: u64, path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let done = look(program, path).and_then(|kind| Extras::of(program).add(kind, path).map(|()| kind).map_err(|e| e.to_string()));
    match done {
        Ok(kind) => {
            renegadelog::info!(Files, "Added \"{}\" to {program:016x}", path.display());
            let what = if kind == Kind::Update { "update" } else { "add-on" };
            format!("The {what} \"{name}\" is used from the next start on. Leave the file where it is.")
        }
        Err(error) => {
            renegadelog::warn!(Files, "\"{}\" cannot be added: {error}", path.display());
            format!("\"{name}\" cannot be added: {error}.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_update_is_used() {
        let root = std::env::temp_dir().join(format!("renegade-extras-{}", std::process::id()));
        let game = root.join("game.nsp");
        fs::create_dir_all(&root).unwrap();
        for name in ["game.nsp", "game.update.nsp", "game.dlc.nsp", "new.nsp", "more.nsp"] {
            fs::write(root.join(name), "").unwrap();
        }
        let open = || Extras::open(root.join("kept/1.json"));
        assert_eq!(open().update(&game), Some(root.join("game.update.nsp")));
        open().add(Kind::Update, &root.join("new.nsp")).unwrap();
        open().add(Kind::AddOn, &root.join("more.nsp")).unwrap();
        open().add(Kind::AddOn, &root.join("gone.nsp")).unwrap();
        assert_eq!(open().update(&game), Some(root.join("new.nsp")));
        assert_eq!(open().add_ons(&game), [root.join("game.dlc.nsp"), root.join("more.nsp")]);
        let all = open().all(&game);
        assert_eq!(all.iter().map(|e| (e.is_on, e.is_beside)).collect::<Vec<_>>(), [(false, true), (true, false), (true, true), (true, false), (true, false)]);
        // Back to the first one, and then to none.
        open().set(&game, &all[0], true).unwrap();
        assert_eq!(open().update(&game), Some(root.join("game.update.nsp")));
        open().set(&game, &all[0], false).unwrap();
        assert_eq!(open().update(&game), None);
        open().set(&game, &all[2], false).unwrap();
        open().forget(&root.join("more.nsp")).unwrap();
        assert!(open().add_ons(&game).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_what_belongs_to_the_game_is_taken() {
        let root = std::env::temp_dir().join(format!("renegade-looked-{}", std::process::id()));
        let add_on = root.join("0100aaaabbbbd001");
        fs::create_dir_all(add_on.join("romfs")).unwrap();
        fs::write(add_on.join("romfs/new"), "new").unwrap();
        fs::write(root.join("else.nsp"), "something else").unwrap();
        assert_eq!(look(0x0100_aaaa_bbbb_c000, &add_on), Ok(Kind::AddOn));
        assert!(look(0x0100_aaaa_bbbb_a000, &add_on).unwrap_err().contains("another game"));
        assert!(look(0x0100_aaaa_bbbb_c000, &root.join("else.nsp")).is_err());
        assert!(look(0x0100_aaaa_bbbb_c000, &root.join("not there")).is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn add_ons_have_numbers_above_the_game() {
        assert!(belongs(0x0100_aaaa_bbbb_d001, 0x0100_aaaa_bbbb_c000));
        assert!(!belongs(0x0100_aaaa_bbbb_f001, 0x0100_aaaa_bbbb_c000));
    }
}
