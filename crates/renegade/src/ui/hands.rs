// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/hands.rs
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


//! The screen that programs open when they want to know who holds which controller.

use egui::{pos2, vec2, Align2, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use renegadekernel::{Choice, Wanted};

use super::dialog::{fit_row, start_here};
use super::icons;
use super::theme::{self, DIM, LINE, PANEL, RAISED, RED, TEXT};
use crate::input::Pad;

const CARD: f32 = 210.0;
const GAP: f32 = 10.0;

pub struct Hands {
    wanted: Wanted,
}

impl Hands {
    pub fn new(wanted: Wanted) -> Hands {
        Hands { wanted }
    }

    fn place(ui: &mut Ui, i: usize, held: Option<&str>, text: Option<&String>) {
        let (rect, _) = ui.allocate_exact_size(vec2(CARD, 132.0), Sense::hover());
        let edge = if held.is_some() { RED } else { LINE };
        ui.painter().rect_filled(rect, 16, if held.is_some() { RAISED } else { PANEL });
        ui.painter().rect_stroke(rect, 16, Stroke::new(1.5, edge), StrokeKind::Inside);
        // One light for each player, as on the controllers themselves.
        for light in 0..4 {
            let at = pos2(rect.left() + 20.0 + light as f32 * 13.0, rect.top() + 20.0);
            let is_on = held.is_some() && light <= i;
            ui.painter().rect_filled(Rect::from_center_size(at, vec2(8.0, 8.0)), 2, if is_on { RED } else { LINE });
        }
        let middle = rect.center();
        let color = if held.is_some() { TEXT } else { LINE };
        icons::small_gamepad(ui.painter(), pos2(rect.right() - 16.0, rect.top() + 20.0), color);
        ui.painter().text(middle, Align2::CENTER_CENTER, format!("Player {}", i + 1), theme::title(21.0), color);
        let below = held.map(str::to_string).or(text.filter(|t| !t.is_empty()).cloned()).unwrap_or("Nobody".into());
        // Long names end early.
        let mut job = egui::text::LayoutJob::simple(below, theme::text(13.5), DIM, rect.width() - 20.0);
        (job.wrap.max_rows, job.break_on_newline) = (1, false);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(middle + vec2(-galley.size().x / 2.0, 24.0), galley, DIM);
    }

    pub fn show(&mut self, ui: &mut Ui, pad: &Pad) -> Option<Choice> {
        let mut choice = None;
        let shown = (self.wanted.most as usize).clamp(1, 4);
        let start = fit_row(ui, shown, CARD, GAP);
        let held = pad.name.clone().unwrap_or("Keyboard".into());
        ui.vertical_centered(|ui| {
            let title = if self.wanted.is_other { "Controllers" } else { "Who holds which controller?" };
            ui.label(RichText::new(title).font(theme::title(25.0)));
            let (least, most) = (self.wanted.least.max(1), self.wanted.most);
            let players = if least >= most { format!("{most}") } else { format!("{least} to {most}") };
            ui.label(RichText::new(format!("The game is for {players} players here")).color(DIM));
            ui.add_space(8.0);
        });
        if !self.wanted.is_other {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                ui.add_space(start);
                for i in 0..shown {
                    Hands::place(ui, i, (i == 0).then_some(&held[..]), self.wanted.texts.get(i));
                }
            });
            ui.add_space(6.0);
        }
        ui.vertical_centered(|ui| {
            if self.wanted.least > 1 {
                ui.label(RichText::new("Renegade has one player so far").color(DIM).size(13.0));
            }
            let done = theme::button(ui, "Ready", theme::STRONG);
            start_here(&done);
            if done.clicked() {
                choice = Some(Choice::Fine);
            }
        });
        choice
    }
}
