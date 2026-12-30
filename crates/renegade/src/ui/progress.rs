// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/progress.rs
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

//! What the loading screen shows while shaders are made ready.

use egui::{vec2, Align2, Color32, FontId, Pos2, Rect, Ui};

use super::theme::{DIM, LINE, RED};

/// A bar that fills up, and the numbers below it.
pub fn show(ui: &Ui, center: Pos2, (done, all): (usize, usize), shown: f32) {
    let track = Rect::from_center_size(center, vec2(320.0, 4.0));
    // Moves on evenly, although many shaders are often done at once.
    let part = ui.ctx().animate_value_with_time(ui.id().with("shaders"), done as f32 / all.max(1) as f32, 0.15);
    let fade = |color: Color32| color.gamma_multiply(shown);
    ui.painter().rect_filled(track, 2.0, fade(LINE));
    ui.painter().rect_filled(track.with_max_x(track.left() + track.width() * part), 2.0, fade(RED));
    let text = format!("Translating and compiling shaders... {done}/{all}");
    let at = center + vec2(0.0, 24.0);
    ui.painter().text(at, Align2::CENTER_CENTER, text, FontId::proportional(15.0), fade(DIM));
}
