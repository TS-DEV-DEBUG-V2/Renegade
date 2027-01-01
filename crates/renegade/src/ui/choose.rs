// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/choose.rs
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


//! The question who plays.

use egui::{pos2, vec2, Align2, ColorImage, CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind};
use egui::{Color32, Response, TextureHandle, TextureOptions, Ui};
use renegadekernel::{Choice, Choosing, User};

use super::dialog::{fit_row, start_here};
use super::theme::{self, mix, DIM, LINE, RED, TEXT};

pub struct Choose {
    wanted: Choosing,
    /// One for each user, made when they are first drawn.
    pictures: Vec<Option<TextureHandle>>,
}

const WHOLE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };
const PICTURE: f32 = 128.0;
const CARD: f32 = 170.0;
const GAP: f32 = 8.0;

fn load(ui: &Ui, user: &User) -> TextureHandle {
    let picture = image::load_from_memory(&user.picture).map(|p| p.to_rgb8()).unwrap_or_default();
    let size = [picture.width() as usize, picture.height() as usize];
    // Without a picture there is at least its color.
    let image = if size[0] == 0 { ColorImage::new([1, 1], theme::DARK_RED) } else { ColorImage::from_rgb(size, &picture) };
    ui.ctx().load_texture(format!("player {}", user.name), image, TextureOptions::LINEAR)
}

impl Choose {
    pub fn new(wanted: Choosing) -> Choose {
        let pictures = vec![None; wanted.users.len()];
        Choose { wanted, pictures }
    }

    fn card(ui: &mut Ui, user: &User, picture: &TextureHandle, is_free: bool) -> Response {
        let sense = if is_free { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(vec2(CARD, 206.0), sense);
        let is_over = is_free && (response.hovered() || response.has_focus());
        let over = theme::ease_out(ui.ctx().animate_bool_with_time(response.id.with("over"), is_over, 0.16));
        let side = PICTURE + 14.0 * over;
        let round = Rect::from_center_size(pos2(rect.center().x, rect.top() + 82.0), vec2(side, side));
        let radius = CornerRadius::same((side / 2.0) as u8);
        let color = if is_free { Color32::WHITE } else { Color32::from_gray(70) };
        let shape = egui::epaint::RectShape::filled(round, radius, color).with_texture(picture.id(), WHOLE);
        ui.painter().add(shape);
        let ring = Stroke::new(2.0 + 2.5 * over, mix(LINE, RED, over));
        ui.painter().rect_stroke(round, side / 2.0, ring, StrokeKind::Outside);
        let name = pos2(rect.center().x, rect.bottom() - 22.0);
        let color = if is_free { mix(DIM, TEXT, over) } else { LINE };
        ui.painter().text(name, Align2::CENTER_CENTER, &user.name, theme::title(18.0 + 2.0 * over), color);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, is_free, &user.name));
        response
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Choice> {
        let mut choice = None;
        let start = fit_row(ui, self.wanted.users.len(), CARD, GAP);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Who is playing?").font(theme::title(27.0)));
            ui.add_space(10.0);
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            ui.add_space(start);
            for (user, picture) in self.wanted.users.iter().zip(&mut self.pictures) {
                let is_free = !self.wanted.taken.contains(&user.id);
                let picture = picture.get_or_insert_with(|| load(ui, user));
                let response = Choose::card(ui, user, picture, is_free);
                if is_free {
                    start_here(&response);
                }
                if response.clicked() {
                    choice = Some(Choice::Player(user.id));
                }
            }
        });
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            if self.wanted.can_skip && theme::button(ui, "Go on without a user", theme::PLAIN).clicked() {
                choice = Some(Choice::Nobody);
            }
            ui.label(RichText::new("New users are made in the launcher, under Account").color(DIM).size(13.0));
        });
        choice
    }
}
