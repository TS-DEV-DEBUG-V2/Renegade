// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell/storage.rs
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

//! The room that the prepared shaders and code of a game take, and a way to throw them away.

use std::fs;
use std::path::{Path, PathBuf};

use egui::Ui;

use crate::ui::rows;
use crate::{data, notes};

/// What is kept for faster starts, by the names of the folders.
const KINDS: [&str; 3] = ["shaders", "code", "reads"];

pub struct Storage {
    files: Vec<PathBuf>,
    bytes: u64,
    /// It was clicked once.
    asked: bool,
}

/// A game's file in a folder, and those that are named after it.
fn belonging(base: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(name)) = (base.parent(), base.file_name().and_then(|n| n.to_str())) else { return Vec::new() };
    let is_mine = |path: &PathBuf| {
        let rest = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix(name));
        // Another game's name can start with the same letters, and names have dots, too.
        path.is_file() && rest.is_some_and(|r| ["", ".code", ".dxil", ".host", ".ready-dx", ".ready-vk"].contains(&r))
    };
    fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(is_mine).collect()
}

impl Storage {
    pub fn of(path: &Path) -> Storage {
        let files: Vec<PathBuf> = KINDS.iter().flat_map(|kind| belonging(&data::cache(kind, path))).collect();
        let bytes = files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum();
        Storage { files, bytes, asked: false }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if self.files.is_empty() {
            return;
        }
        let note = format!("{}. Without them, the next start takes longer.", notes::size(self.bytes));
        let label = if self.asked { "Really?" } else { "Clear" };
        if !rows::action(ui, "Prepared shaders and code", &note, label) {
            return;
        }
        if !std::mem::replace(&mut self.asked, true) {
            return;
        }
        for file in self.files.drain(..) {
            if let Err(error) = fs::remove_file(&file) {
                renegadelog::error!(Files, "{} cannot be deleted: {error}", file.display());
            }
        }
    }
}

#[test]
fn only_files_of_the_game() {
    let folder = std::env::temp_dir().join(format!("renegade-storage-{}", std::process::id()));
    fs::create_dir_all(folder.join("Game.dxil")).unwrap();
    for name in ["Game", "Game.host", "Game.code", "Game2", "Game.nsp", "Other"] {
        fs::write(folder.join(name), name).unwrap();
    }
    let mut found = belonging(&folder.join("Game"));
    found.sort();
    assert_eq!(found, ["Game", "Game.code", "Game.host"].map(|n| folder.join(n)));
    fs::remove_dir_all(&folder).unwrap();
}
