// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/debug.rs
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

//! The settings that show how games draw. They are for people who want to know why something looks wrong or is slow.

use egui::Ui;
use renegaderender::View;

use crate::settings::Settings;
use crate::ui::rows;

const VIEWS: [(View, &str); 5] = [
    (View::Off, "Off"),
    (View::Boxes, "Visibility boxes"),
    (View::Wires, "Wireframe"),
    (View::Overdraw, "Overdraw"),
    (View::Draws, "Draw calls"),
];

pub fn show(ui: &mut Ui, settings: &mut Settings) -> bool {
    let note = match settings.view {
        View::Off => "Shows how the game makes its pictures. Games are slower while one of these is on.",
        View::Boxes => "The boxes with which the game asks what can be seen. What is inside of a hidden one is not drawn.",
        View::Wires => "The edges of all triangles, also of those behind something.",
        View::Overdraw => "How often each pixel is drawn: blue is once, green and yellow are more, and white is ten times.",
        View::Draws => "Everything that is drawn at once has a color of its own. Fewer colors are faster.",
    };
    rows::choice(ui, "Debug view", note, &mut settings.view, &VIEWS)
}
