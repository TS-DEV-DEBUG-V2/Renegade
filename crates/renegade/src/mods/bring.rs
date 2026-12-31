// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/mods/bring.rs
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

//! Brings mods into the folder where games look for them, from folders and ZIP files. Whoever made them often put some
//! folders around, as they are for consoles.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{backups, data};
use crate::imports::zip;

/// How deep the parts of a mod can be, as in `name/atmosphere/contents/number/romfs`.
const DEEPEST: usize = 6;

fn folders(of: &Path) -> Vec<PathBuf> {
    let mut all: Vec<_> = fs::read_dir(of).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    all.sort();
    all
}

/// The folders that have `romfs` or `exefs` in them.
fn roots(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if ["romfs", "exefs"].iter().any(|part| folder.join(part).is_dir()) {
        found.push(folder.to_path_buf());
    } else if depth < DEEPEST {
        folders(folder).iter().for_each(|f| roots(f, depth + 1, found));
    }
}

/// The number of a program, if a folder is named after one.
fn number(folder: &Path) -> Option<u64> {
    let name = folder.file_name()?.to_str()?;
    (name.len() == 16).then(|| u64::from_str_radix(name, 16).ok()).flatten()
}

/// Copies what is in `from` to the mods of a program in `to`, and returns their names.
fn bring_to(program: u64, from: &Path, name: &str, to: &Path) -> Result<Vec<String>, String> {
    let mut all = Vec::new();
    roots(from, 0, &mut all);
    let was_there = !all.is_empty();
    all.retain(|root| number(root).is_none_or(|n| n == program));
    if all.is_empty() {
        return Err(if was_there { "it is for another game" } else { "it has no folder named romfs or exefs" }.into());
    }
    let mut names = Vec::new();
    for root in &all {
        // Numbers and folders around everything do not say what it is.
        let own = (all.len() > 1 && number(root).is_none()).then(|| root.file_name()).flatten();
        let name = own.map_or(name.to_string(), |n| n.to_string_lossy().into_owned());
        let free = (1..).map(|i| if i == 1 { name.clone() } else { format!("{name} {i}") }).find(|n| !to.join(n).exists());
        let name = free.unwrap_or(name);
        for part in ["romfs", "exefs"].iter().filter(|p| root.join(p).is_dir()) {
            copy(&root.join(part), &to.join(&name).join(part)).map_err(|e| e.to_string())?;
        }
        names.push(name);
    }
    Ok(names)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for path in backups::list(from)? {
        let new = to.join(&path);
        fs::create_dir_all(new.parent().unwrap_or(to))?;
        fs::copy(from.join(&path), new)?;
    }
    Ok(())
}

fn bring(program: u64, from: &Path) -> Result<Vec<String>, String> {
    let to = data::mods(program);
    if from.is_dir() {
        let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
        return bring_to(program, from, &name, &to);
    }
    let name = from.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let bytes = fs::read(from).map_err(|e| e.to_string())?;
    if !zip::is_zip(&bytes) {
        return Err("only folders and ZIP files can be added. Unpack others first".into());
    }
    let part = data::folder().join("mods").join(format!("{program:016x}.part"));
    let _ = fs::remove_dir_all(&part);
    let done = zip::unpack(&bytes, &part).map_err(|e| e.to_string()).and_then(|()| bring_to(program, &part, &name, &to));
    let _ = fs::remove_dir_all(&part);
    done
}

/// Brings a mod, and tells the user what came of it.
pub fn told(program: u64, from: &Path) -> String {
    match bring(program, from) {
        Ok(names) => {
            let names = names.join("\", \"");
            renegadelog::info!(Files, "Added the mod \"{names}\" to {program:016x}");
            format!("The mod \"{names}\" is used from the next start on.")
        }
        Err(error) => {
            renegadelog::warn!(Files, "The mod \"{}\" cannot be added: {error}", from.display());
            format!("The mod cannot be added: {error}.")
        }
    }
}

#[test]
fn mods_are_found_in_folders_around_them() {
    let root = std::env::temp_dir().join(format!("renegade-bring-{}", std::process::id()));
    let (from, to) = (root.join("from"), root.join("to"));
    let write = |path: &str| {
        fs::create_dir_all(from.join(path).parent().unwrap()).unwrap();
        fs::write(from.join(path), path).unwrap();
    };
    write("one/atmosphere/contents/0100000000000abc/romfs/a/b");
    write("one/atmosphere/contents/0100000000000def/romfs/a/b");
    write("two/Hats/romfs/hat");
    write("two/Shoes/exefs/main.ips");
    write("three/readme");
    let bring = |name: &str| bring_to(0x0100_0000_0000_0abc, &from.join(name), "Mine", &to);
    assert_eq!(bring("one").unwrap(), ["Mine"]);
    assert!(to.join("Mine/romfs/a/b").is_file());
    assert_eq!(bring("one").unwrap(), ["Mine 2"]);
    assert_eq!(bring("two").unwrap(), ["Hats", "Shoes"]);
    assert!(bring("three").is_err());
    assert_eq!(bring_to(1, &from.join("one"), "x", &to), Err("it is for another game".into()));
    fs::remove_dir_all(&root).unwrap();
}
