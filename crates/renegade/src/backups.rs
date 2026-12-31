// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/backups.rs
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

//! Copies of saves, made before a game starts, for when something goes wrong with one. Only a few are kept, and only if
//! something changed since the last.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How many copies each game has.
const MOST: usize = 5;

/// Every file in a folder and those inside, by its place there.
fn files(folder: &Path, inside: &Path, all: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(folder.join(inside))? {
        let (entry, at) = (entry.as_ref().map_err(|e| io::Error::new(e.kind(), e.to_string()))?, inside);
        let place = at.join(entry.file_name());
        match entry.file_type()? {
            t if t.is_dir() => files(folder, &place, all)?,
            t if t.is_file() => all.push(place),
            // Links could lead anywhere.
            _ => {}
        }
    }
    Ok(())
}

/// All files in a folder, in order.
pub fn list(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut all = Vec::new();
    files(folder, Path::new(""), &mut all)?;
    all.sort();
    Ok(all)
}

fn are_same(a: &Path, b: &Path, names: &[PathBuf]) -> bool {
    let same = |name: &PathBuf| std::fs::read(a.join(name)).ok() == std::fs::read(b.join(name)).ok();
    list(b).is_ok_and(|other| other == names) && names.iter().all(same)
}

/// The copies in a folder, the oldest first. Their names are when they were made, in seconds.
pub fn copies(folder: &Path) -> Vec<(u64, PathBuf)> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = entries.filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path()))).collect();
    all.sort();
    all
}

/// Copies a game's saves if there is something new. Returns whether it did.
pub fn keep(saves: &Path, copies_in: &Path) -> io::Result<bool> {
    if !saves.is_dir() {
        return Ok(false);
    }
    let names = list(saves)?;
    let before = copies(copies_in);
    if names.is_empty() || before.last().is_some_and(|last| are_same(saves, &last.1, &names)) {
        return Ok(false);
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let number = before.last().map_or(now, |last| now.max(last.0 + 1));
    // It only gets its name once it is complete.
    let (new, unfinished) = (copies_in.join(number.to_string()), copies_in.join("unfinished"));
    if unfinished.exists() {
        std::fs::remove_dir_all(&unfinished)?;
    }
    for name in &names {
        let to = unfinished.join(name);
        std::fs::create_dir_all(to.parent().unwrap_or(&unfinished))?;
        std::fs::copy(saves.join(name), to)?;
    }
    std::fs::rename(&unfinished, new)?;
    for (_, old) in before.iter().take((before.len() + 1).saturating_sub(MOST)) {
        std::fs::remove_dir_all(old)?;
    }
    Ok(true)
}

#[test]
fn only_a_few_copies_that_differ_are_kept() {
    let root = std::env::temp_dir().join(format!("renegade-backups-{}", std::process::id()));
    let (saves, to) = (root.join("saves"), root.join("copies"));
    assert!(!keep(&saves, &to).unwrap(), "there is nothing yet");
    std::fs::create_dir_all(saves.join("user")).unwrap();
    for i in 0..MOST as u8 + 3 {
        std::fs::write(saves.join("user/main"), [i; 100]).unwrap();
        assert!(keep(&saves, &to).unwrap());
        assert!(!keep(&saves, &to).unwrap(), "nothing changed");
    }
    let all = copies(&to);
    assert_eq!(all.len(), MOST);
    assert_eq!(std::fs::read(all[0].1.join("user/main")).unwrap(), [3; 100]);
    assert_eq!(std::fs::read(all[MOST - 1].1.join("user/main")).unwrap(), [MOST as u8 + 2; 100]);
    std::fs::remove_dir_all(root).unwrap();
}
