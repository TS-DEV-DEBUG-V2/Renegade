// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell/saves.rs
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

//! The saves of one game, in its options: bringing them from other emulators and files, going back, and giving them away.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{RichText, Ui};

use super::{ago, Action};
use crate::imports::{self, Found};
use crate::ui::theme::{self, DIM};
use crate::ui::rows;
use crate::{backups, data, notes};

/// What there is, looked up once when the page opens.
pub struct Saves {
    program: u64,
    has_one: bool,
    found: Vec<Found>,
    /// Copies from before the game started, by when they were made.
    copies: Vec<(u64, PathBuf)>,
    /// What would replace a save, and was clicked once.
    asked: Option<PathBuf>,
}

impl Saves {
    pub fn of(program: u64) -> Saves {
        let mut copies = backups::copies(&data::backups().join(format!("{program:016x}")));
        copies.reverse();
        let has_one = backups::list(&imports::place(program)).is_ok_and(|f| !f.is_empty());
        Saves { program, has_one, found: imports::find(program), copies, asked: None }
    }

    fn row(&mut self, ui: &mut Ui, name: &str, note: &str, from: PathBuf, actions: &mut Vec<Action>) {
        let is_asked = self.asked.as_ref() == Some(&from);
        let label = if is_asked { "Replace mine?" } else { "Use this one" };
        if rows::action(ui, name, note, label) {
            // Nobody should lose one by a single click, although there is a copy.
            if self.has_one && !is_asked {
                self.asked = Some(from);
            } else {
                (self.asked, self.has_one) = (None, true);
                actions.push(Action::BringSave(self.program, from));
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        theme::heading(ui, "Saves");
        let note = if self.has_one { "What you have now is copied first, so you can go back." } else { "This game has no save yet." };
        ui.label(RichText::new(note).color(DIM));
        for one in self.found.clone() {
            self.row(ui, &format!("From {}", one.from), &about(&one), one.folder, actions);
        }
        for (made, folder) in self.copies.clone() {
            let past = SystemTime::now().duration_since(UNIX_EPOCH + Duration::from_secs(made)).unwrap_or_default();
            self.row(ui, "Copy made by Renegade", &format!("From {}", ago(past.as_secs())), folder, actions);
        }
        let note = "A save that you downloaded or copied. ZIP files are unpacked.";
        if rows::action(ui, "From a file", note, "Choose a file") {
            actions.push(Action::ChooseSave(self.program, false));
        }
        let note = "The folder of a save, or the whole folder of another emulator.";
        if rows::action(ui, "From a folder", note, "Choose a folder") {
            actions.push(Action::ChooseSave(self.program, true));
        }
        if self.has_one && rows::action(ui, "Keep it elsewhere", "Puts your save into a ZIP file.", "Export") {
            actions.push(Action::ExportSave(self.program));
        }
    }
}

fn about(one: &Found) -> String {
    let past = SystemTime::now().duration_since(one.changed).unwrap_or_default();
    let files = if one.files == 1 { "1 file".into() } else { format!("{} files", one.files) };
    let size = notes::size(one.bytes);
    format!("Changed {}, {files}, {size}", ago(past.as_secs()))
}

#[test]
fn saves_are_described() {
    let one = Found { from: "Eden", folder: PathBuf::new(), files: 2, bytes: 3 << 20, changed: SystemTime::now() };
    assert_eq!(about(&one), "Changed just now, 2 files, 3.0 MB");
}
