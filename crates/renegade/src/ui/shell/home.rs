// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell/home.rs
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

//! The library as consoles show it: who plays and the time at the top, the games in one row, and round buttons for
//! everything else.

use std::time::Duration;

use egui::{pos2, vec2, Align2, Color32, Key, Rect, Sense, Stroke, StrokeKind, Ui};

use super::{show_cover, Action, Page, Shell};
use crate::settings::Saved;
use crate::ui::controls::Held;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, ease_out, mix, DIM, LINE, RAISED, RED, TEXT};

/// Games in the row. The others are on the page with all of them.
const MOST: usize = 12;

const BUTTONS: [(Icon, &str); 7] = [
    (Icon::All, "All games"),
    (Icon::Pictures, "Pictures"),
    (Icon::AddFolder, "Add a folder"),
    (Icon::Gamepad, "Controllers"),
    (Icon::Settings, "Settings"),
    (Icon::Fullscreen, "Full screen"),
    (Icon::Power, "Quit"),
];

#[derive(Default)]
pub struct Home {
    /// The round button that arrows and gamepads are at. Otherwise they are in the row.
    button: Option<usize>,
    /// Whether they are at the tile after the last game, which only opens all games when it is pressed.
    at_more: bool,
    /// Instead of the row, all games are shown, with the search.
    pub shows_all: bool,
}

/// The color of the frame around what is chosen, which slowly gets brighter and darker.
fn glow(ui: &Ui) -> Color32 {
    const STEP: Duration = Duration::from_millis(50);
    let time = ui.input(|i| i.time) as f32;
    ui.ctx().request_repaint_after(STEP);
    mix(RED, Color32::from_rgb(255, 150, 120), 0.5 + 0.5 * (time * 3.2).sin())
}

impl Shell {
    pub(super) fn home(&mut self, ui: &mut Ui, saved: &mut Saved, held: &Held, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let top = Rect::from_min_size(area.min, vec2(area.width(), 58.0));
        let bottom = Rect::from_min_max(pos2(area.left(), area.bottom() - 40.0), area.max);
        self.people(ui, top, saved, held, actions);
        self.hints(ui, bottom, held, actions);
        let middle = Rect::from_min_max(top.left_bottom(), bottom.right_top());
        // The names, the tiles, a line about the chosen one, and the buttons.
        let side = (middle.height() - 262.0).clamp(120.0, 330.0);
        let rest = (middle.height() - side - 262.0).max(0.0);
        let tiles = Rect::from_min_size(pos2(area.left(), middle.top() + 72.0 + rest * 0.35), vec2(area.width(), side));
        self.row(ui, tiles, saved, actions);
        let buttons = tiles.bottom() + 104.0 + rest * 0.3;
        self.buttons(ui, pos2(area.center().x, buttons), actions);
    }

    /// Who can play, and the time.
    fn people(&mut self, ui: &mut Ui, area: Rect, saved: &mut Saved, held: &Held, actions: &mut Vec<Action>) {
        const SIZE: f32 = 46.0;
        let accounts = &mut saved.settings.accounts;
        let playing = accounts.index();
        let mut x = area.left() + SIZE / 2.0 + 4.0;
        let mut chosen = None;
        for (i, account) in accounts.all().iter().enumerate() {
            let rect = Rect::from_center_size(pos2(x, area.center().y), vec2(SIZE, SIZE));
            let person = ui.interact(rect, ui.id().with(("person", i)), Sense::CLICK).on_hover_text(account.shown_name());
            let over = ease_out(ui.ctx().animate_bool_with_time(person.id.with("over"), person.hovered(), 0.2));
            self.pictures.paint(ui, account, rect.expand(over * 2.5));
            let color = if i == playing { RED } else { mix(LINE, TEXT, over) };
            ui.painter().circle_stroke(rect.center(), SIZE / 2.0 + 3.0 + over * 2.5, Stroke::new(2.5, color));
            person.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, i == playing, account.shown_name()));
            if person.clicked() {
                chosen = Some(i);
            }
            x += SIZE + 16.0;
        }
        match chosen {
            // The one who plays already has a page.
            Some(i) if i == playing => self.go_to(Page::Settings),
            Some(i) => {
                accounts.choose(i);
                actions.push(Action::Save);
            }
            None => {}
        }
        let mut right = pos2(area.right() - 4.0, area.center().y);
        if let Some((hours, minutes)) = crate::clock::now() {
            let text = format!("{hours}:{minutes:02}");
            right.x = ui.painter().text(right, Align2::RIGHT_CENTER, text, theme::title(27.0), TEXT).left() - 26.0;
            // The next minute has to show, also when nothing else happens.
            ui.ctx().request_repaint_after(Duration::from_secs(5));
        }
        if held.pad.name.is_some() {
            let left = icons::small_gamepad(ui.painter(), right, TEXT);
            ui.painter().circle_filled(pos2(left - 9.0, right.y), 3.5, Color32::from_rgb(110, 230, 140));
        }
    }

    fn row(&mut self, ui: &mut Ui, area: Rect, saved: &Saved, actions: &mut Vec<Action>) {
        const GAP: f32 = 16.0;
        let count = self.entries.len().min(MOST);
        let has_more = self.entries.len() > MOST;
        let at = self.entries.iter().position(|e| Some(&e.program.path) == self.chosen.as_ref()).unwrap_or(0).min(count - 1);
        let step = area.height() + GAP;
        let all = (count + has_more as usize) as f32 * step - GAP;
        // The chosen one is always whole, with a piece of the next one.
        let most = (all - area.width() + 8.0).max(0.0);
        let first = ui.data_mut(|d| *d.get_temp_mut_or_default::<f32>(ui.id().with("first")));
        let at_more = self.home.at_more && has_more;
        let place = if at_more { count } else { at } as f32 * step;
        let mut to = first.min(place - step * 0.45).max(place + step * 1.45 - area.width()).clamp(0.0, most);
        if ui.rect_contains_pointer(area.expand(20.0)) {
            to = (to - ui.input(|i| i.smooth_scroll_delta.x + i.smooth_scroll_delta.y)).clamp(0.0, most);
        }
        ui.data_mut(|d| d.insert_temp(ui.id().with("first"), to));
        let shift = ui.ctx().animate_value_with_time(ui.id().with("shift"), to, 0.16);

        // Tiles go out of the page at its sides, but not into what is above and below.
        let screen = ui.ctx().screen_rect();
        let visible = Rect::from_min_max(pos2(screen.left(), area.top() - 60.0), pos2(screen.right(), area.bottom() + 50.0));
        let painter = ui.painter().with_clip_rect(visible);
        let is_here = self.home.button.is_none() && !at_more;
        for i in 0..count {
            let rect = Rect::from_min_size(pos2(area.left() + 4.0 + i as f32 * step - shift, area.top()), vec2(area.height(), area.height()));
            if !rect.intersects(visible) {
                continue;
            }
            let entry = &self.entries[i];
            let tile = ui.interact(rect, ui.id().with(("tile", &entry.program.path)), Sense::CLICK);
            let over = ease_out(ui.ctx().animate_bool_with_time(tile.id.with("over"), tile.hovered(), 0.2));
            let down = ui.ctx().animate_bool_with_time(tile.id.with("down"), tile.is_pointer_button_down_on(), 0.08);
            let chosen = ease_out(ui.ctx().animate_bool_with_time(tile.id.with("chosen"), i == at, 0.22));
            let picture = rect.expand(over * 2.0 + chosen * 3.0 - down * 5.0);
            let [r, g, b] = entry.color.map(|v| (v * 255.0) as u8);
            let light = mix(Color32::from_black_alpha(120), Color32::from_rgb(r, g, b).gamma_multiply(0.6), chosen);
            painter.add(egui::Shadow { offset: [0, 10], blur: 34, spread: 0, color: light }.as_shape(picture, 8));
            ui.scope(|ui| {
                ui.set_clip_rect(visible);
                show_cover(ui, picture, entry, 6);
            });
            if entry.program.problem.is_some() {
                painter.rect_filled(picture, 6, Color32::from_black_alpha(150));
                painter.text(picture.center(), Align2::CENTER_CENTER, "Encrypted", theme::text(16.0), TEXT);
            }
            if i == at {
                let color = if is_here { glow(ui) } else { LINE };
                let gap = 4.0 + 8.0 * (1.0 - chosen);
                painter.rect_stroke(picture.expand(gap), 10, Stroke::new(4.0, color), StrokeKind::Outside);
                let name = ui.painter().layout_no_wrap(entry.program.name.clone(), theme::title(25.0), mix(RED, TEXT, 0.25));
                let x = (picture.center().x - name.size().x / 2.0).min(area.right() - name.size().x).max(area.left());
                painter.galley(pos2(x, picture.top() - 48.0), name, RED);
                let note = super::details(&entry.program, saved.played.get(&entry.program.path)).replace('\n', "   ");
                let (note, color) = match &entry.program.problem {
                    Some(problem) => (problem.clone(), Color32::from_rgb(255, 150, 130)),
                    None => (note, DIM),
                };
                let note = ui.painter().layout_no_wrap(note, theme::text(14.5), color);
                let x = (picture.center().x - note.size().x / 2.0).min(area.right() - note.size().x).max(area.left());
                painter.galley(pos2(x, picture.bottom() + 20.0), note, color);
            }
            tile.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, i == at, &self.entries[i].program.name));
            if tile.clicked() || tile.secondary_clicked() {
                let was_chosen = i == at;
                (self.home.button, self.home.at_more) = (None, false);
                self.choose(i, actions);
                if tile.secondary_clicked() {
                    self.open_options();
                } else if was_chosen {
                    actions.push(Action::Wave(picture.center(), 0.9));
                    self.play(actions);
                }
            }
        }
        if has_more {
            let rect = Rect::from_min_size(pos2(area.left() + 4.0 + count as f32 * step - shift, area.top()), vec2(area.height(), area.height()));
            let more = ui.interact(rect, ui.id().with("more"), Sense::CLICK);
            painter.rect_filled(rect, 6, if more.hovered() { LINE } else { RAISED });
            icons::paint(&painter, Icon::All, Rect::from_center_size(rect.center(), vec2(64.0, 64.0)), TEXT);
            if at_more {
                let color = if self.home.button.is_none() { glow(ui) } else { LINE };
                painter.rect_stroke(rect.expand(4.0), 10, Stroke::new(4.0, color), StrokeKind::Outside);
            }
            if at_more || more.hovered() {
                painter.text(pos2(rect.center().x, rect.bottom() + 28.0), Align2::CENTER_CENTER, "All games", theme::text(15.0), TEXT);
            }
            more.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "All games"));
            if more.clicked() {
                self.home.shows_all = true;
            }
        }
    }

    fn buttons(&mut self, ui: &mut Ui, middle: egui::Pos2, actions: &mut Vec<Action>) {
        const SIZE: f32 = 58.0;
        const STEP: f32 = 84.0;
        let start = middle.x - STEP * (BUTTONS.len() - 1) as f32 / 2.0;
        for (i, (icon, name)) in BUTTONS.into_iter().enumerate() {
            let center = pos2(start + i as f32 * STEP, middle.y);
            let button = ui.interact(Rect::from_center_size(center, vec2(SIZE, SIZE)), ui.id().with(("round", i)), Sense::CLICK);
            let is_here = self.home.button == Some(i);
            let over = ease_out(ui.ctx().animate_bool_with_time(button.id.with("over"), is_here || button.hovered(), 0.18));
            let down = ui.ctx().animate_bool_with_time(button.id.with("down"), button.is_pointer_button_down_on(), 0.08);
            let size = SIZE / 2.0 + over * 3.0 - down * 4.0;
            let shadow = egui::Shadow { offset: [0, 5], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
            ui.painter().add(shadow.as_shape(Rect::from_center_size(center, vec2(size, size) * 2.0), size as u8));
            ui.painter().circle_filled(center, size, mix(RAISED, LINE, over));
            icons::paint(ui.painter(), icon, Rect::from_center_size(center, vec2(26.0, 26.0) * (1.0 + over * 0.08)), mix(TEXT, RED, over));
            if is_here {
                ui.painter().circle_stroke(center, size + 5.0, Stroke::new(3.5, glow(ui)));
            }
            if over > 0.0 {
                let at = pos2(center.x, center.y + SIZE / 2.0 + 20.0);
                ui.painter().text(at, Align2::CENTER_CENTER, name, theme::text(15.0), mix(RED, TEXT, 0.25).gamma_multiply(over));
            }
            button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
            if button.clicked() {
                self.press(icon, actions);
            }
        }
    }

    fn press(&mut self, icon: Icon, actions: &mut Vec<Action>) {
        match icon {
            Icon::All => self.home.shows_all = true,
            Icon::Pictures => actions.push(Action::ShowFolder(crate::data::screenshots())),
            Icon::AddFolder => actions.push(Action::ChooseFolder),
            Icon::Gamepad => self.go_to(Page::Controls),
            Icon::Settings => self.go_to(Page::Settings),
            Icon::Fullscreen => actions.push(Action::Fullscreen),
            Icon::Power => actions.push(Action::Quit),
        }
    }

    /// The line at the bottom with what the buttons do.
    fn hints(&mut self, ui: &mut Ui, area: Rect, held: &Held, actions: &mut Vec<Action>) {
        ui.painter().hline(area.x_range(), area.top(), Stroke::new(1.0, LINE));
        let y = area.center().y + 4.0;
        let has_pad = held.pad.name.is_some();
        let mut right = area.right() - 4.0;
        for (key, name) in [(if has_pad { "A" } else { "Enter" }, "Start"), (if has_pad { "+" } else { "O" }, "Options")] {
            let text = ui.painter().layout_no_wrap(name.into(), theme::text(16.0), TEXT);
            let key = ui.painter().layout_no_wrap(key.into(), theme::title(14.0), theme::PANEL);
            let round = vec2((key.size().x + 12.0).max(24.0), 24.0);
            let width = round.x + 9.0 + text.size().x;
            let rect = Rect::from_min_size(pos2(right - width, y - 15.0), vec2(width, 30.0));
            let hint = ui.interact(rect, ui.id().with(("hint", name)), Sense::CLICK);
            let color = if hint.hovered() { RED } else { TEXT };
            let place = Rect::from_min_size(pos2(rect.left(), y - 12.0), round);
            ui.painter().rect_filled(place, 12, color);
            ui.painter().galley(place.center() - key.size() / 2.0, key, theme::PANEL);
            ui.painter().galley_with_override_text_color(pos2(place.right() + 9.0, y - text.size().y / 2.0), text, color);
            if hint.clicked() {
                match name {
                    "Start" => self.play(actions),
                    _ => self.open_options(),
                }
            }
            right = rect.left() - 28.0;
        }
        let name = held.pad.name.as_deref().unwrap_or("Keyboard and mouse");
        ui.painter().text(pos2(area.left() + 4.0, y), Align2::LEFT_CENTER, name, theme::text(14.5), DIM);
    }

    /// Arrows, and what chooses or leaves.
    pub(super) fn home_keys(&mut self, ui: &egui::Context, actions: &mut Vec<Action>) {
        let count = |key| ui.input(|i| i.num_presses(key)) as isize;
        let by = count(Key::ArrowRight) - count(Key::ArrowLeft);
        if count(Key::ArrowDown) != 0 && self.home.button.is_none() {
            self.home.button = Some(0);
        } else if count(Key::ArrowUp) != 0 || count(Key::Escape) != 0 {
            self.home.button = None;
        }
        let games = self.entries.len().min(MOST);
        match &mut self.home.button {
            Some(at) => *at = at.saturating_add_signed(by).min(BUTTONS.len() - 1),
            None if by != 0 && games != 0 => {
                let at = self.entries.iter().position(|e| Some(&e.program.path) == self.chosen.as_ref()).unwrap_or(0);
                let (to, at_more) = moved(at, self.home.at_more, by, games, self.entries.len() > games);
                self.home.at_more = at_more;
                self.choose(to, actions);
            }
            None => {}
        }
        if count(Key::Enter) != 0 {
            match self.home.button {
                Some(at) => self.press(BUTTONS[at].0, actions),
                None if self.home.at_more => self.home.shows_all = true,
                None => self.play(actions),
            }
        }
    }
}

/// Where arrows go in the row: the game, and whether the tile after all games is chosen instead.
fn moved(at: usize, at_more: bool, by: isize, games: usize, has_more: bool) -> (usize, bool) {
    let from = if at_more { games } else { at };
    let to = from.saturating_add_signed(by).min(games - 1 + has_more as usize);
    (to.min(games - 1), to == games)
}

#[cfg(test)]
#[test]
fn the_end_of_the_row_is_a_place_of_its_own() {
    assert_eq!(moved(11, false, 1, 12, true), (11, true));
    // More of the same key stays there, and the other way is the last game again.
    assert_eq!(moved(11, true, 3, 12, true), (11, true));
    assert_eq!(moved(11, true, -1, 12, true), (11, false));
    // Without more games, the row ends with the last one.
    assert_eq!(moved(2, false, 1, 3, false), (2, false));
    assert_eq!(moved(0, false, -1, 3, false), (0, false));
}
