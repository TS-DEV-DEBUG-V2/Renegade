// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/console.rs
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

//! The settings of the console that games see, and what happens while another window is in use.

use egui::Ui;
use renegadekernel::{LANGUAGES, REGIONS};

use crate::settings::Settings;
use crate::ui::rows;

pub fn show(ui: &mut Ui, settings: &mut Settings) -> bool {
    let mut language = LANGUAGES.iter().position(|l| l.0 == settings.language).unwrap_or(1);
    let names: Vec<(usize, &str)> = LANGUAGES.iter().map(|l| l.1).enumerate().collect();
    let note = "Most games follow it. Counts from the next start of a game.";
    let mut changed = rows::choice(ui, "Language", note, &mut language, &names);
    if changed {
        settings.language = LANGUAGES[language].0.into();
    }
    let names: Vec<(u32, &str)> = (0..).zip(REGIONS).collect();
    changed |= rows::choice(ui, "Region", "Where the console says that it was sold.", &mut settings.region, &names);
    const SPEEDS: [(u32, &str); 5] = [(50, "0.5x"), (150, "1.5x"), (200, "2x"), (300, "3x"), (500, "5x")];
    let note = "How fast games go while you hold Tab, if this computer can.";
    changed |= rows::choice(ui, "Fast forward", note, &mut settings.fast, &SPEEDS);
    changed |= rows::switch(ui, "Pause in the background", "Games stop while you use another window.", &mut settings.pauses_away);
    changed |= rows::switch(ui, "Mute in the background", "Games are silent while you use another window.", &mut settings.mutes_away);
    changed
}
