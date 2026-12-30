// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/looks.rs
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

//! Settings for how sharp and how smooth programs look. They count at once, also while something runs.

use egui::{vec2, Align, Layout, RichText, Ui};

use crate::settings::{Settings, Smoothing};
use crate::ui::theme;

/// In percent of the pixels that programs ask for in each direction.
const RESOLUTIONS: [(u32, &str); 8] = [
    (50, "0.5x"),
    (75, "0.75x"),
    (100, "1x"),
    (150, "1.5x"),
    (200, "2x"),
    (300, "3x"),
    (400, "4x"),
    (600, "6x"),
];

const METHODS: [(Smoothing, &str); 4] = [
    (Smoothing::Off, "Off"),
    (Smoothing::Mix, "Mix"),
    (Smoothing::Motion, "Motion"),
    (Smoothing::Fine, "Fine motion"),
];

const TIMES: [(u32, &str); 6] = [(2, "x2"), (3, "x3"), (4, "x4"), (5, "x5"), (6, "x6"), (8, "x8")];

/// The value between two buttons that go to the one before and after it. Its place is the one in the middle if it is unknown.
fn steps<T: PartialEq + Copy>(ui: &mut Ui, name: &str, now: &mut T, all: &[(T, &str)]) -> bool {
    const WIDTH: f32 = 112.0;
    let place = all.iter().position(|v| v.0 == *now);
    let at = place.unwrap_or(all.len() / 2);
    let mut to = at;
    ui.spacing_mut().item_spacing.x = 6.0;
    // The layout goes from right to left.
    ui.push_id(name, |ui| {
        if ui.add_enabled_ui(at + 1 < all.len(), |ui| theme::button(ui, "+", theme::PLAIN).clicked()).inner {
            to = at + 1;
        }
        ui.allocate_ui_with_layout(vec2(WIDTH, 40.0), Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
            ui.label(RichText::new(if place.is_some() { all[at].1 } else { "Your own" }).font(theme::title(18.0)));
        });
        if ui.add_enabled_ui(at > 0, |ui| theme::button(ui, "-", theme::PLAIN).clicked()).inner {
            to = at - 1;
        }
    });
    if to != at {
        *now = all[to].0;
    }
    to != at
}

pub fn show(ui: &mut Ui, settings: &mut Settings) -> bool {
    let mut changed = theme::setting(ui, "Resolution", "How many times more pixels than on the console. Needs a faster GPU.", |ui| {
        steps(ui, "resolution", &mut settings.resolution, &RESOLUTIONS)
    });
    let note = match settings.smoothing {
        Smoothing::Off => "Makes pictures between those of the game, for smoother motion.",
        Smoothing::Mix => "Mixes two pictures. Needs almost nothing, but motion looks soft.",
        Smoothing::Motion => "Follows what moves. A good choice for most games.",
        Smoothing::Fine => "Follows smaller things too, and needs a faster GPU.",
    };
    changed |= theme::setting(ui, "Frame generation", note, |ui| steps(ui, "smoothing", &mut settings.smoothing, &METHODS));
    if settings.smoothing != Smoothing::Off {
        let note = "As many pictures for each one of the game, up to what your screen can show. Buttons react a little later.";
        changed |= theme::setting(ui, "Pictures", note, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| steps(ui, "times", &mut settings.times, &TIMES)).inner
        });
    }
    changed
}
