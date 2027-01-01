// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/seats.rs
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

//! The settings for where the console is and how many people play.

use egui::Ui;

use super::rows;
use crate::players::Hold;
use crate::settings::Settings;

pub fn show(ui: &mut Ui, settings: &mut Settings) -> bool {
    let note = "As if the console was in its dock. Games draw at 1080p then, which takes more of the graphics card.";
    let mut changed = rows::switch(ui, "TV mode", note, &mut settings.docked);
    const HOLDS: [(Hold, &str); 3] = [(Hold::Console, "The console"), (Hold::Pro, "Pro controller"), (Hold::Pair, "Two halves")];
    let note = "What games think that you hold. In TV mode, or with more players, the console becomes a pro controller.";
    changed |= rows::choice(ui, "Controller", note, &mut settings.hold, &HOLDS);
    const PLAYERS: [(u32, &str); 8] =
        [(1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5"), (6, "6"), (7, "7"), (8, "8")];
    let note = "Each has a gamepad. If there is one too few, the first player has the keyboard.";
    changed | rows::choice(ui, "Players", note, &mut settings.players, &PLAYERS)
}
