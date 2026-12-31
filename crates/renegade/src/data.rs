// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/data.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! Where saves, settings and pictures are: with the user's data, so that they survive when Renegade is deleted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The folder for everything that belongs to the user. `RENEGADE_DATA` puts it elsewhere.
pub fn folder() -> PathBuf {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(folder) = set("RENEGADE_DATA") {
        return folder;
    }
    let home = || set("HOME").unwrap_or_default();
    let base = if cfg!(windows) {
        set("APPDATA").unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support")
    } else {
        set("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
    };
    base.join("Renegade")
}

pub fn saves() -> PathBuf {
    folder().join("saves")
}

/// Copies of saves from before games started.
pub fn backups() -> PathBuf {
    folder().join("backups")
}

/// Where someone puts mods for a program.
pub fn mods(program: u64) -> PathBuf {
    folder().join("mods").join(format!("{program:016x}"))
}

pub fn settings() -> PathBuf {
    folder().join("settings.json")
}

pub fn screenshots() -> PathBuf {
    folder().join("screenshots")
}

/// What was worked out for a program and would take time again, like its shaders. It can be deleted.
pub fn cache(kind: &str, program: &Path) -> PathBuf {
    let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
    folder().join("cache").join(kind).join(name)
}

pub fn last_log() -> PathBuf {
    folder().join("last-run.txt")
}

/// Where Renegade itself is, or the project while it is developed.
pub fn program() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let beside = exe.parent().unwrap_or(Path::new("."));
    beside.ancestors().find(|a| a.join("ROADMAP.md").is_file()).unwrap_or(beside).to_path_buf()
}

/// Makes the folder, and brings along what earlier versions kept next to the program. That stays there as well.
pub fn prepare() -> io::Result<()> {
    let new = folder();
    fs::create_dir_all(&new)?;
    bring(&program().join("user"), &new)
}

fn bring(old: &Path, new: &Path) -> io::Result<()> {
    let mut brought = 0;
    if old.join("launcher.json").is_file() && !new.join("settings.json").exists() {
        fs::copy(old.join("launcher.json"), new.join("settings.json"))?;
        brought += 1;
    }
    // Game by game, so that nothing newer is ever replaced.
    for game in fs::read_dir(old.join("saves")).into_iter().flatten().flatten() {
        let to = new.join("saves").join(game.file_name());
        if game.file_type()?.is_dir() && !to.exists() {
            // It only gets its name once it is complete.
            let part = new.join("saves").join(format!("{}.part", game.file_name().to_string_lossy()));
            if part.exists() {
                fs::remove_dir_all(&part)?;
            }
            copy_folder(&game.path(), &part)?;
            fs::rename(&part, &to)?;
            brought += 1;
        }
    }
    if brought != 0 {
        renegadelog::info!(Files, "Brought {brought} saves and settings from \"{}\"", old.display());
    }
    Ok(())
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_saves_come_along_but_never_replace_new_ones() {
        let root = std::env::temp_dir().join(format!("renegade-data-{}", std::process::id()));
        let (old, new) = (root.join("user"), root.join("new"));
        fs::create_dir_all(old.join("saves/1/deep")).unwrap();
        fs::create_dir_all(old.join("saves/2")).unwrap();
        fs::create_dir_all(new.join("saves/2")).unwrap();
        fs::write(old.join("launcher.json"), "{}").unwrap();
        fs::write(old.join("saves/1/deep/a"), "old").unwrap();
        fs::write(old.join("saves/2/b"), "old").unwrap();
        fs::write(new.join("saves/2/b"), "new").unwrap();
        for _ in 0..2 {
            bring(&old, &new).unwrap();
        }
        let read = |path: &str| fs::read_to_string(new.join(path)).unwrap();
        assert_eq!([read("saves/1/deep/a"), read("saves/2/b"), read("settings.json")], ["old", "new", "{}"]);
        assert!(old.join("saves/1/deep/a").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
