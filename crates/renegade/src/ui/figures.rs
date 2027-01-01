// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/figures.rs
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

//! The page on which figures are made: all of them at the top, and the parts of the chosen one below.

use std::collections::HashMap;

use egui::{pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui};
use renegadekernel::{Mii, MiiPart as Part, LONGEST_MII_NAME, MOST_MIIS};

use super::accounts::{card, Pictures};
use super::face;
use super::statue::{Statue, View};
use super::theme::{self, DIM};
use crate::accounts::SIZE;
use crate::figures::Figure;
use crate::settings::Settings;
use crate::ui::rows;

/// The groups of parts.
#[derive(Clone, Copy, PartialEq, Default)]
enum Group {
    #[default]
    Face,
    Hair,
    Eyes,
    Brows,
    Nose,
    Mouth,
    Beard,
    Glasses,
    Mole,
    Body,
}

const GROUPS: [(Group, &str); 10] = [
    (Group::Face, "Face"), (Group::Hair, "Hair"), (Group::Eyes, "Eyes"), (Group::Brows, "Eyebrows"), (Group::Nose, "Nose"),
    (Group::Mouth, "Mouth"), (Group::Beard, "Beard"), (Group::Glasses, "Glasses"), (Group::Mole, "Mole"), (Group::Body, "Body"),
];

/// What can be changed about a part.
enum Values {
    Shapes(&'static [(u8, &'static str)]),
    /// Named colors from a number on.
    Colors(&'static [(&'static str, [u8; 3])], u8),
    /// Any number that programs know.
    Any,
    OnOff,
    Percent,
}

fn parts(group: Group) -> Vec<(Part, &'static str, Values)> {
    use Values::*;
    match group {
        Group::Face => vec![
            (Part::Face, "Shape", Shapes(&face::FACE)), (Part::Skin, "Color", Colors(&face::SKINS, 0)),
            (Part::Wrinkles, "Wrinkles", OnOff), (Part::Makeup, "Red cheeks", OnOff),
        ],
        Group::Hair => vec![
            (Part::Hair, "Shape", Shapes(&face::HAIR)), (Part::HairColor, "Color", Colors(&face::HAIRS, 0)),
            (Part::HairFlip, "Turned around", OnOff),
        ],
        Group::Eyes => vec![
            (Part::Eyes, "Shape", Shapes(&face::EYE)), (Part::EyeColor, "Color", Colors(&face::EYES, 8)), (Part::EyeSize, "Size", Any),
            (Part::EyeHeight, "Height", Any), (Part::EyeTurn, "Turn", Any), (Part::EyeX, "Apart", Any), (Part::EyeY, "Down", Any),
        ],
        Group::Brows => vec![
            (Part::Brows, "Shape", Shapes(&face::BROW)), (Part::BrowColor, "Color", Colors(&face::HAIRS, 0)), (Part::BrowSize, "Size", Any),
            (Part::BrowHeight, "Thickness", Any), (Part::BrowTurn, "Turn", Any), (Part::BrowX, "Apart", Any), (Part::BrowY, "Down", Any),
        ],
        Group::Nose => vec![(Part::Nose, "Shape", Shapes(&face::NOSE)), (Part::NoseSize, "Size", Any), (Part::NoseY, "Down", Any)],
        Group::Mouth => vec![
            (Part::Mouth, "Shape", Shapes(&face::MOUTH)), (Part::MouthColor, "Color", Colors(&face::MOUTHS, 19)),
            (Part::MouthSize, "Size", Any), (Part::MouthHeight, "Height", Any), (Part::MouthY, "Down", Any),
        ],
        Group::Beard => vec![
            (Part::Beard, "Beard", Shapes(&face::BEARD)), (Part::Mustache, "Mustache", Shapes(&face::MUSTACHE)),
            (Part::BeardColor, "Color", Colors(&face::HAIRS, 0)), (Part::MustacheSize, "Size of the mustache", Any),
            (Part::MustacheY, "Mustache down", Any),
        ],
        Group::Glasses => vec![
            (Part::Glasses, "Shape", Shapes(&face::GLASS)), (Part::GlassesColor, "Color", Colors(&face::GLASSES, 14)),
            (Part::GlassesSize, "Size", Any), (Part::GlassesY, "Down", Any),
        ],
        Group::Mole => {
            vec![(Part::Mole, "Mole", OnOff), (Part::MoleSize, "Size", Any), (Part::MoleX, "To the right", Any), (Part::MoleY, "Down", Any)]
        }
        Group::Body => vec![
            (Part::Color, "Favorite color", Colors(&face::SHIRTS, 0)), (Part::Height, "Height", Percent), (Part::Build, "Build", Percent),
        ],
    }
}

/// What a surprise may choose from. Places and sizes stay as they are, so that it still is a face.
fn surprises() -> Vec<(Part, Vec<u8>)> {
    let mut all: Vec<(Part, Vec<u8>)> = GROUPS.iter().flat_map(|g| parts(g.0)).filter_map(|(part, _, values)| match values {
        Values::Shapes(shapes) => Some((part, shapes.iter().map(|s| s.0).collect())),
        Values::Colors(colors, first) => Some((part, (first..first + colors.len() as u8).collect())),
        _ => None,
    }).collect();
    for (part, values) in &mut all {
        // Most faces have neither.
        if matches!(part, Part::Beard | Part::Mustache | Part::Glasses) {
            values.extend([0; 12]);
        }
    }
    all
}

/// The large figure that can be turned.
struct Stage {
    id: String,
    look: Vec<u8>,
    statue: Statue,
    /// How it was drawn last.
    view: View,
    texture: TextureHandle,
}

fn shown(figure: &Figure) -> Mii {
    figure.mii().unwrap_or_else(|| Mii::new([1; 16], ""))
}

#[derive(Default)]
pub struct Creator {
    chosen: usize,
    group: Group,
    /// Pictures of figures, and what they looked like then.
    drawn: HashMap<String, (Vec<u8>, TextureHandle)>,
    /// How many of them were drawn in this frame.
    fresh: usize,
    stage: Option<Stage>,
    view: Option<View>,
    /// Whether the whole figure is seen, and not only its head.
    is_whole: bool,
    /// What became of the last wish.
    note: String,
}

impl Creator {
    fn paint(&mut self, ui: &Ui, figure: &Figure, rect: Rect) {
        let Some(texture) = self.texture(ui.ctx(), figure) else { return };
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let radius = CornerRadius::same((rect.width() / 2.0) as u8);
        ui.painter().add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, whole));
    }

    /// The picture for a card. Only one is drawn in a frame, so that many of them do not stop everything, and until its
    /// turn comes, a figure keeps the picture that it had.
    fn texture(&mut self, context: &Context, figure: &Figure) -> Option<egui::TextureId> {
        const SIDE: u32 = 128;
        let old = self.drawn.get(&figure.id);
        let is_wrong = old.is_none_or(|d| d.0 != figure.look);
        if is_wrong && self.fresh > 0 {
            context.request_repaint();
        }
        if !is_wrong || self.fresh > 0 {
            return old.map(|d| d.1.id());
        }
        self.fresh += 1;
        let image = ColorImage::from_rgb([SIDE as usize; 2], Statue::new(&shown(figure)).face(SIDE).as_raw());
        let texture = context.load_texture(format!("figure {}", figure.id), image, TextureOptions::LINEAR);
        let id = texture.id();
        self.drawn.insert(figure.id.clone(), (figure.look.clone(), texture));
        Some(id)
    }

    /// The large figure, which the mouse turns.
    fn turntable(&mut self, ui: &mut Ui, figure: &Figure, side: f32) {
        const PER_POINT: f32 = 0.012;
        let (rect, answer) = ui.allocate_exact_size(vec2(side, side), Sense::click_and_drag());
        // From a bit to the side, so that one sees that it is not flat.
        let mut view = self.view.unwrap_or(View { turn: 0.35, tilt: 0.06, far: 0.0 });
        let way = answer.drag_delta();
        view.turn = (view.turn + way.x * PER_POINT) % std::f32::consts::TAU;
        view.tilt = (view.tilt + way.y * PER_POINT).clamp(-0.5, 0.9);
        if answer.clicked() {
            self.is_whole = !self.is_whole;
        }
        let is_whole = self.is_whole || self.group == Group::Body;
        view.far = ui.ctx().animate_bool_with_time(answer.id.with("far"), is_whole, 0.25);
        self.view = Some(view);
        let answer = answer.on_hover_cursor(egui::CursorIcon::Grab);
        answer.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Your Mii in 3D"));

        // Twice as fine as the screen, for smooth edges.
        let fine = ((side * ui.ctx().pixels_per_point()) as usize * 2).clamp(128, 1024);
        let draw = |statue: &Statue| ColorImage::from_rgb([fine; 2], statue.draw(view, fine).as_raw());
        match self.stage.as_mut().filter(|s| s.id == figure.id && s.look == figure.look) {
            Some(stage) if stage.view == view && stage.texture.size() == [fine; 2] => {}
            Some(stage) => {
                stage.texture.set(draw(&stage.statue), TextureOptions::LINEAR);
                stage.view = view;
            }
            None => {
                let statue = Statue::new(&shown(figure));
                let texture = ui.ctx().load_texture("figure in 3D", draw(&statue), TextureOptions::LINEAR);
                self.stage = Some(Stage { id: figure.id.clone(), look: figure.look.clone(), statue, view, texture });
            }
        }
        if let Some(stage) = &self.stage {
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            let shape = egui::epaint::RectShape::filled(rect, CornerRadius::same(28), Color32::WHITE);
            ui.painter().add(shape.with_texture(stage.texture.id(), whole));
        }
        ui.label(RichText::new("Drag to turn it, click to see more or less of it").size(13.0).color(DIM));
    }

    /// Returns whether something changed.
    pub fn show(&mut self, ui: &mut Ui, pictures: &mut Pictures, settings: &mut Settings) -> bool {
        const WIDEST: f32 = 980.0;
        self.fresh = 0;
        let mut changed = false;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(WIDEST));
            theme::heading(ui, "Mii creator");
            let note = "Games that know Miis show them with these looks. All shapes are our own, so they differ a bit from those \
                        of the console.";
            ui.label(RichText::new(note).size(14.0).color(DIM));
            ui.add_space(6.0);
            changed |= self.all(ui, &mut settings.figures);
            if settings.figures.is_empty() {
                return;
            }
            self.chosen = self.chosen.min(settings.figures.len() - 1);
            ui.add_space(12.0);
            changed |= self.edit(ui, pictures, settings);
        });
        changed
    }

    fn all(&mut self, ui: &mut Ui, figures: &mut Vec<Figure>) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(14.0, 14.0);
            for (i, figure) in figures.iter().enumerate() {
                let is_chosen = i == self.chosen;
                if ui.push_id(&figure.id, |ui| card(ui, &figure.name, is_chosen, |ui, rect| self.paint(ui, figure, rect))).inner {
                    (self.chosen, self.note) = (i, String::new());
                }
            }
            let plus = |ui: &Ui, rect: Rect| {
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "+", theme::title(46.0), DIM);
            };
            if figures.len() < MOST_MIIS && card(ui, "New Mii", false, plus) {
                figures.push(Figure::new());
                (self.chosen, self.note, changed) = (figures.len() - 1, String::new(), true);
            }
        });
        changed
    }

    fn edit(&mut self, ui: &mut Ui, pictures: &mut Pictures, settings: &mut Settings) -> bool {
        const PICTURE: f32 = 300.0;
        let figure = &mut settings.figures[self.chosen];
        let Some(mut mii) = figure.mii() else {
            // Somebody broke the settings.
            settings.figures.remove(self.chosen);
            return true;
        };
        let (mut changed, mut is_gone) = (false, false);
        let has_room = ui.available_width() > 720.0;
        let mut all = |ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.set_width(PICTURE);
                self.turntable(ui, figure, PICTURE);
                ui.add_space(8.0);
                let field = egui::TextEdit::singleline(&mut figure.name).char_limit(LONGEST_MII_NAME).hint_text("Name").desired_width(PICTURE - 28.0);
                changed |= ui.add(field.margin(vec2(14.0, 13.0))).changed();
                ui.add_space(4.0);
                if theme::button(ui, "Surprise me", theme::STRONG).clicked() {
                    figure.surprise(&surprises());
                    changed = true;
                }
                if theme::button(ui, "Use for my account", theme::PLAIN).clicked() {
                    let account = settings.accounts.playing();
                    self.note = match account.put_picture(&Statue::new(&mii).face(SIZE)) {
                        Ok(()) => format!("{} has this picture now.", account.shown_name()),
                        Err(error) => format!("That did not work: {error}"),
                    };
                    pictures.forget(account.id());
                }
                is_gone = theme::button(ui, "Remove", theme::PLAIN).clicked();
                ui.label(RichText::new(&self.note).size(13.5).color(DIM));
            });
            ui.add_space(20.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                rows::choice(ui, "Part", "", &mut self.group, &GROUPS);
                let mut is_new = false;
                for (part, name, values) in parts(self.group) {
                    is_new |= ui.push_id(name, |ui| change(ui, &mut mii, part, name, values)).inner;
                }
                if is_new {
                    figure.look = mii.look().to_vec();
                    changed = true;
                }
            });
        };
        if has_room {
            ui.horizontal_top(all);
        } else {
            all(ui);
        }
        if is_gone {
            let gone = settings.figures.remove(self.chosen);
            self.drawn.remove(&gone.id);
            self.note.clear();
        }
        changed || is_gone
    }
}

/// One row for one part. Returns whether it was changed.
fn change(ui: &mut Ui, mii: &mut Mii, part: Part, name: &str, values: Values) -> bool {
    let mut now = mii.get(part);
    let (least, _, most) = Mii::limits(part);
    let changed = match values {
        Values::Shapes(shapes) => rows::choice(ui, name, "", &mut now, shapes),
        Values::Colors(colors, first) => {
            // Glasses and others start as black, which has a number of its own.
            let mut all: Vec<(u8, &str)> = colors.iter().zip(first..).map(|(color, i)| (i, color.0)).collect();
            if part == Part::GlassesColor {
                all.insert(0, (8, "Black"));
            }
            rows::choice(ui, name, "", &mut now, &all)
        }
        Values::Any => {
            let names: Vec<_> = (least..=most).map(|v| (v, (v - least + 1).to_string())).collect();
            let all: Vec<_> = names.iter().map(|(v, name)| (*v, name.as_str())).collect();
            rows::choice(ui, name, "", &mut now, &all)
        }
        Values::OnOff => {
            let mut on = now != 0;
            let changed = rows::switch(ui, name, "", &mut on);
            if changed {
                now = on as u8;
            }
            changed
        }
        Values::Percent => {
            let percent = (now as f32 / most as f32 * 100.0).round() as u32;
            let mut wanted = percent;
            let changed = rows::slider(ui, name, "", &mut wanted, 100);
            if changed {
                now = (wanted as f32 / 100.0 * most as f32).round() as u8;
            }
            changed
        }
    };
    if changed {
        mii.set(part, now);
    }
    changed
}

#[test]
fn surprises_are_faces() {
    let mut figure = Figure::new();
    for _ in 0..20 {
        figure.surprise(&surprises());
        let mii = figure.mii().unwrap();
        assert_eq!(mii.look(), figure.look);
        assert_eq!(mii.get(Part::EyeY), Mii::limits(Part::EyeY).1);
    }
}

#[test]
fn a_figure_can_be_made_with_keys() {
    let context = theme::context();
    let (mut creator, mut pictures, mut settings) = (Creator::default(), Pictures::default(), Settings::default());
    settings.figures.push(Figure::new());
    for group in GROUPS {
        creator.group = group.0;
        let _ = context.run(egui::RawInput::default(), |context| {
            egui::CentralPanel::default().show(context, |ui| assert!(!creator.show(ui, &mut pictures, &mut settings)));
        });
    }
}
