// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell/own.rs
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

//! The settings of one game, in its options.

use std::path::Path;

use egui::Ui;

use crate::own;
use crate::settings::Saved;
use crate::ui::{console, graphics, menu, rows, theme};

/// Returns whether something changed.
pub fn show(ui: &mut Ui, path: &Path, saved: &mut Saved) -> bool {
    theme::heading(ui, "Settings");
    let key = own::key(path);
    let mut is_on = saved.games.contains_key(&key);
    let note = if is_on { "They only count for this game." } else { "Now it uses the same settings as all games." };
    let mut changed = rows::switch(ui, "Own settings for this game", note, &mut is_on);
    if changed {
        if is_on {
            // It starts with what counted before.
            saved.games.insert(key.clone(), own::of(&saved.settings));
        } else {
            saved.games.remove(&key);
        }
    }
    let Some(own) = saved.games.get_mut(&key) else { return changed };
    let mut settings = own::with(&saved.settings, own);
    let is_new = graphics::picture(ui, &mut settings) | menu::while_playing(ui, &mut settings) | console::show(ui, &mut settings);
    if is_new {
        // The path of a DLL belongs to the computer, and is chosen on the same page.
        saved.settings.lossless.clone_from(&settings.lossless);
        *own = own::of(&settings);
        changed = true;
    }
    changed
}
