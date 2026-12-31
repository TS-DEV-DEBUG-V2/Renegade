// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell/extras.rs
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

//! The updates and add-ons of one game, in its options.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};

use super::Action;
use crate::extras::{Extra, Extras, Kind};
use crate::ui::rows;
use crate::ui::theme::{self, DIM};

/// Looked up once when the page opens, and after each change.
pub struct Page {
    program: u64,
    game: PathBuf,
    kept: Extras,
    all: Vec<Extra>,
}

fn note(one: &Extra) -> String {
    let kind = if one.kind == Kind::Update { "Update" } else { "Add-on" };
    let folder = one.path.parent().unwrap_or(Path::new("")).display();
    match (one.is_there, one.is_beside) {
        (false, _) => format!("{kind}. It is not in {folder} any more"),
        (_, true) => format!("{kind}, next to the game"),
        _ => format!("{kind}, in {folder}"),
    }
}

impl Page {
    pub fn of(program: u64, game: &Path) -> Page {
        let kept = Extras::of(program);
        Page { program, all: kept.all(game), kept, game: game.to_path_buf() }
    }

    pub fn show(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        theme::heading(ui, "Updates and add-ons");
        if self.all.is_empty() {
            let text = "Add the ones that you dumped from your console. They have to be decrypted, like the game.";
            ui.label(RichText::new(text).color(DIM));
        }
        let mut done = Ok(());
        let mut is_new = false;
        for one in &self.all {
            let name = one.path.file_name().unwrap_or_default().to_string_lossy();
            let mut is_on = one.is_on;
            // What is off or gone can also leave the list, unless it would be found again.
            if !one.is_beside && !(one.is_there && one.is_on) && rows::action(ui, &name, &note(one), "Take off the list") {
                (done, is_new) = (self.kept.forget(&one.path), true);
            }
            if one.is_there && rows::switch(ui, &name, &note(one), &mut is_on) {
                (done, is_new) = (self.kept.set(&self.game, one, is_on), true);
            }
        }
        if let Err(error) = done {
            renegadelog::error!(Files, "The list of updates and add-ons cannot be saved: {error}");
        }
        if is_new {
            self.all = self.kept.all(&self.game);
        }
        if rows::action(ui, "Add a file", "An NSP, XCI or NCA file. It stays where it is.", "Choose a file") {
            actions.push(Action::ChooseExtra(self.program, false));
        }
        if rows::action(ui, "Add a folder", "An extracted update or add-on.", "Choose a folder") {
            actions.push(Action::ChooseExtra(self.program, true));
        }
    }
}

#[test]
fn notes_say_where_it_is() {
    let one = Extra { kind: Kind::AddOn, path: "games/x.nsp".into(), is_on: true, is_beside: false, is_there: true };
    assert_eq!(note(&one), "Add-on, in games");
    assert_eq!(note(&Extra { is_beside: true, kind: Kind::Update, ..one }), "Update, next to the game");
}
