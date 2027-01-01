// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/trouble.rs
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


//! Error messages that programs let the system show.

use egui::{RichText, ScrollArea, Ui};
use renegadekernel::{Choice, Trouble};

use super::dialog::start_here;
use super::theme::{self, DIM, RED};

/// Whether the longer text is open.
#[derive(Default)]
pub struct Shown {
    has_details: bool,
}

/// What is said where the program has no words of its own.
const USUAL: &str = "Something went wrong.";

pub fn show(ui: &mut Ui, trouble: &Trouble, shown: &mut Shown) -> Option<Choice> {
    const WIDTH: f32 = 620.0;
    let mut choice = None;
    ui.set_width(WIDTH.min(ui.available_width()));
    ui.label(RichText::new(format!("Error {}", trouble.code)).font(theme::title(22.0)).color(RED));
    ui.add_space(4.0);
    let has_more = !trouble.details.is_empty() && trouble.details != trouble.text;
    let text = match &trouble.text[..] {
        "" if has_more => &trouble.details,
        "" => USUAL,
        text => text,
    };
    let text = if shown.has_details { &trouble.details } else { text };
    let most = (ui.ctx().screen_rect().height() - 260.0).max(80.0);
    ScrollArea::vertical().max_height(most).show(ui, |ui| ui.label(RichText::new(text).size(17.0)));
    ui.add_space(4.0);
    ui.label(RichText::new("The game shows this message, not Renegade.").color(DIM).size(13.0));
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let done = theme::button(ui, "OK", theme::STRONG);
        start_here(&done);
        if done.clicked() {
            choice = Some(Choice::Fine);
        }
        let more = if shown.has_details { "Less" } else { "Details" };
        if has_more && !trouble.text.is_empty() && theme::button(ui, more, theme::PLAIN).clicked() {
            shown.has_details ^= true;
        }
    });
    choice
}
