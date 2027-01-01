// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/dialog.rs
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


//! The system's own screens over the picture of a program: who plays, error messages and controllers. They work with a
//! gamepad, a keyboard, a mouse and fingers, like the menus.

use std::time::Instant;

use egui::{Align2, Color32, Context, Frame, Margin, Stroke, Ui};
use renegadekernel::{Choice, Screen};

use super::{choose::Choose, hands::Hands, theme, trouble};
use crate::input::Pad;

/// What is on it, with what its own file remembers.
enum Kind {
    Players(Choose),
    Trouble(renegadekernel::Trouble, trouble::Shown),
    Controllers(Hands),
}

pub struct Dialog {
    kind: Kind,
    since: Instant,
    choice: Option<Choice>,
}

impl Dialog {
    /// `None` for web pages, which are no part of this.
    pub fn new(screen: Screen) -> Option<Dialog> {
        let kind = match screen {
            Screen::Players(wanted) => Kind::Players(Choose::new(wanted)),
            Screen::Trouble(trouble) => Kind::Trouble(trouble, Default::default()),
            Screen::Controllers(wanted) => Kind::Controllers(Hands::new(wanted)),
            Screen::Page(_) => return None,
        };
        Some(Dialog { kind, since: Instant::now(), choice: None })
    }

    /// The button for going back.
    pub fn back(&mut self) {
        self.choice = Some(Choice::Closed);
    }

    /// What was chosen, once.
    pub fn take_choice(&mut self) -> Option<Choice> {
        self.choice.take()
    }

    /// `players` is how many play, which the screen for controllers changes.
    pub fn show(&mut self, context: &Context, pads: &[Pad], players: &mut u32) {
        let shown = theme::ease_out(self.since.elapsed().as_secs_f32() / 0.28);
        if shown < 1.0 {
            context.request_repaint();
        }
        let screen = context.screen_rect();
        let below = context.layer_painter(egui::LayerId::new(egui::Order::Background, "dialog shade".into()));
        below.rect_filled(screen, 0.0, Color32::from_black_alpha((185.0 * shown) as u8));
        // Everything is there from the start, and only slides the last bit.
        let area = egui::Area::new("dialog".into()).order(egui::Order::Foreground);
        area.anchor(Align2::CENTER_CENTER, [0.0, 42.0 * (1.0 - shown)]).show(context, |ui| {
            ui.multiply_opacity(shown);
            let frame = Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::LINE)).corner_radius(22);
            frame.inner_margin(Margin::symmetric(34, 28)).show(ui, |ui| {
                ui.set_max_width(screen.width() - 80.0);
                let choice = self.fill(ui, pads, players);
                self.choice = self.choice.take().or(choice);
            });
        });
    }

    fn fill(&mut self, ui: &mut Ui, pads: &[Pad], players: &mut u32) -> Option<Choice> {
        match &mut self.kind {
            Kind::Players(choose) => choose.show(ui),
            Kind::Trouble(what, shown) => trouble::show(ui, what, shown),
            Kind::Controllers(hands) => hands.show(ui, pads, players),
        }
    }
}

/// Gives the panel the width that a row of cards needs, and returns how far from the left the row starts.
pub(super) fn fit_row(ui: &mut Ui, cards: usize, width: f32, gap: f32) -> f32 {
    const LEAST: f32 = 400.0;
    let row = cards as f32 * (width + gap) - gap;
    let whole = row.max(LEAST).min(ui.available_width());
    ui.set_width(whole);
    ((whole - row) / 2.0).max(0.0)
}

/// Gives the focus to something if nothing has it, so that a gamepad has somewhere to start.
pub(super) fn start_here(response: &egui::Response) {
    if response.ctx.memory(|m| m.focused().is_none()) {
        response.request_focus();
    }
}
