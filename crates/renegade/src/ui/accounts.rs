// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/accounts.rs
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

//! Choosing who plays, and changing names and pictures.

use std::collections::HashMap;

use egui::{pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind};
use egui::{TextureHandle, TextureOptions, Ui};

use super::shell::Action;
use super::theme::{self, mix, DIM, LINE, RED, TEXT};
use crate::accounts::{Account, Accounts, LONGEST_NAME, SIZE};

/// The pictures of the accounts, loaded when they are first seen.
#[derive(Default)]
pub struct Pictures(HashMap<String, TextureHandle>);

const WHOLE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

impl Pictures {
    fn get(&mut self, context: &Context, account: &Account) -> &TextureHandle {
        self.0.entry(account.id().to_owned()).or_insert_with(|| {
            let image = ColorImage::from_rgb([SIZE as usize; 2], account.pixels().as_raw());
            context.load_texture(format!("account {}", account.id()), image, TextureOptions::LINEAR)
        })
    }

    /// One of them changed.
    pub fn forget(&mut self, id: &str) {
        self.0.remove(id);
    }

    /// Paints a round picture.
    pub fn paint(&mut self, ui: &Ui, account: &Account, rect: Rect) {
        let radius = CornerRadius::same((rect.width() / 2.0).min(255.0) as u8);
        let texture = self.get(ui.ctx(), account).id();
        ui.painter().add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, WHOLE));
    }
}

/// Someone to choose, or the way to a new account. Returns whether it was clicked.
pub(super) fn card(ui: &mut Ui, name: &str, is_playing: bool, paint: impl FnOnce(&Ui, Rect)) -> bool {
    const PICTURE: f32 = 84.0;
    let (rect, response) = ui.allocate_exact_size(vec2(140.0, 156.0), Sense::click());
    let face = theme::paint_button(ui, &response, if is_playing { theme::CHOSEN } else { theme::PLAIN });
    let over = ui.ctx().animate_bool_with_time(response.id.with("over"), response.hovered() || response.has_focus(), 0.2);
    let shown = ui.ctx().animate_bool_with_time(response.id.with("playing"), is_playing, 0.25);
    let side = PICTURE + 6.0 * theme::ease_out(over);
    let picture = Rect::from_center_size(pos2(face.center().x, face.top() + 16.0 + PICTURE / 2.0), vec2(side, side));
    paint(ui, picture);
    let ring = Stroke::new(2.0 + shown, mix(LINE, RED, shown));
    ui.painter().rect_stroke(picture, side / 2.0, ring, StrokeKind::Outside);
    let galley = ui.painter().layout(name.into(), theme::text(16.0), TEXT, rect.width() - 16.0);
    let at = pos2(face.center().x - galley.size().x / 2.0, face.bottom() - 40.0);
    ui.painter().with_clip_rect(face).galley(at, galley, TEXT);
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, is_playing, name));
    response.clicked()
}

/// Returns whether something changed.
pub fn show(ui: &mut Ui, pictures: &mut Pictures, accounts: &mut Accounts, actions: &mut Vec<Action>) -> bool {
    let mut changed = false;
    theme::heading(ui, "Account");
    ui.label(RichText::new("Games show the name and the picture. Everyone has their own saves.").size(14.0).color(DIM));
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
        let mut chosen = None;
        for (i, account) in accounts.all().iter().enumerate() {
            let paint = |ui: &Ui, rect| pictures.paint(ui, account, rect);
            let is_clicked = ui.push_id(account.id(), |ui| card(ui, account.shown_name(), i == accounts.index(), paint)).inner;
            if is_clicked && i != accounts.index() {
                chosen = Some(i);
            }
        }
        if let Some(i) = chosen {
            accounts.choose(i);
            changed = true;
        }
        let plus = |ui: &Ui, rect: Rect| {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "+", theme::title(46.0), DIM);
        };
        if !accounts.is_full() && card(ui, "New account", false, plus) {
            accounts.add();
            changed = true;
        }
    });
    ui.add_space(8.0);
    let can_remove = accounts.can_remove();
    changed |= theme::setting(ui, "Name", "Up to 10 letters.", |ui| {
        let name = &mut accounts.playing().name;
        let field = egui::TextEdit::singleline(name).char_limit(LONGEST_NAME).hint_text("Renegade").desired_width(220.0);
        ui.add(field.margin(vec2(14.0, 13.0))).changed()
    });
    let id = accounts.playing().id().to_owned();
    theme::setting(ui, "Picture", "The middle of any PNG, JPEG, BMP or WebP file.", |ui| {
        if theme::button(ui, "Use the logo", theme::PLAIN).clicked() {
            accounts.playing().remove_picture();
            pictures.forget(&id);
        }
        if theme::button(ui, "Choose", theme::PLAIN).clicked() {
            actions.push(Action::ChoosePicture(id.clone()));
        }
    });
    if can_remove {
        changed |= theme::setting(ui, "Take off the list", "The saves of this account stay in the folder with your data.", |ui| {
            let is_removed = theme::button(ui, "Remove", theme::PLAIN).clicked();
            if is_removed {
                accounts.remove();
            }
            is_removed
        });
    }
    changed
}
