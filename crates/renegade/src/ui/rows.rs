// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/rows.rs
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

//! Settings that are a whole row each. With a gamepad or the arrow keys, up and down go from row to row, left and right
//! change what is in it, and A does what is most likely wanted. The mouse can use every part of them too.

use egui::{pos2, vec2, Align2, Color32, EventFilter, Id, Key, Rect, Response, Sense, Stroke, StrokeKind, Ui};

use crate::ui::theme::{self, DIM, LINE, RAISED, RED, TEXT};

const HEIGHT: f32 = 66.0;
/// The place for values, at the right.
const VALUE: f32 = 300.0;

fn wanted() -> Id {
    Id::new("first row")
}

/// The next row that is drawn gets the focus.
pub fn focus_first(context: &egui::Context) {
    context.data_mut(|d| d.insert_temp(wanted(), true));
}

/// Gives this the focus if it is the first since that was asked for.
pub fn take_focus(ui: &Ui, response: &Response) {
    // The first pass of an area only measures, and would lose it again.
    if !ui.is_sizing_pass() && ui.data_mut(|d| d.remove_temp::<bool>(wanted())).is_some() {
        response.request_focus();
    }
}

/// How often this key was pressed while the row had the focus.
fn presses(ui: &Ui, response: &Response, key: Key) -> i32 {
    if response.has_focus() { ui.input(|i| i.num_presses(key)) as i32 } else { 0 }
}

/// Paints a row and its name. Returns the place for the value.
fn row(ui: &mut Ui, name: &str, note: &str) -> (Response, Rect) {
    row_with(ui, name, note, VALUE)
}

/// The same with less or more room for the value, which leaves the rest to the note.
fn row_with(ui: &mut Ui, name: &str, note: &str, value: f32) -> (Response, Rect) {
    let width = ui.available_width();
    let value = value.min(width * 0.45);
    let text = |size: f32, text: &str, color| ui.painter().layout(text.into(), theme::text(size), color, width - value - 40.0);
    let has_note = !note.is_empty();
    let (title, note) = (text(17.0, name, TEXT), text(13.0, note, DIM));
    let both = title.size().y + if !has_note { 0.0 } else { note.size().y + 2.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT.max(both + 22.0)), Sense::click());
    take_focus(ui, &response);
    if response.has_focus() {
        // Left and right belong to the value.
        let filter = EventFilter { horizontal_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
    }
    let is_here = response.has_focus() || response.hovered();
    let lit = ui.ctx().animate_bool_with_time(response.id.with("lit"), is_here, 0.1);
    let painter = ui.painter();
    painter.rect_filled(rect, 12, theme::mix(Color32::from_black_alpha(60), RAISED, lit));
    if response.has_focus() {
        painter.rect_stroke(rect.shrink(1.0), 12, Stroke::new(2.0, RED), StrokeKind::Inside);
    }
    let top = rect.center().y - both / 2.0;
    let below = top + title.size().y + 2.0;
    painter.galley(pos2(rect.left() + 18.0, top), title, TEXT);
    painter.galley(pos2(rect.left() + 18.0, below), note, DIM);
    (response, Rect::from_min_max(pos2(rect.right() - value, rect.top()), rect.max - vec2(14.0, 0.0)))
}

/// Something that is done when it is chosen. `true` if it was.
pub fn action(ui: &mut Ui, name: &str, note: &str, label: &str) -> bool {
    let text = ui.painter().layout_no_wrap(label.into(), theme::text(15.0), TEXT);
    let size = text.size() + vec2(30.0, 14.0);
    let (response, place) = row_with(ui, name, note, size.x + 14.0);
    let rect = Rect::from_min_size(pos2(place.right() - size.x, place.center().y - size.y / 2.0), size);
    let color = if response.hovered() || response.has_focus() { RED } else { LINE };
    ui.painter().rect_filled(rect, 9, color);
    ui.painter().galley(rect.center() - text.size() / 2.0, text, TEXT);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    response.clicked()
}

/// Something that is on or off. `true` if it was changed.
pub fn switch(ui: &mut Ui, name: &str, note: &str, on: &mut bool) -> bool {
    let (response, place) = row_with(ui, name, note, 110.0);
    let (left, right) = (presses(ui, &response, Key::ArrowLeft) != 0, presses(ui, &response, Key::ArrowRight) != 0);
    let to = if response.clicked() { !*on } else { (*on || right) && !left };
    let changed = to != *on;
    *on = to;
    let at = ui.ctx().animate_bool(response.id.with("on"), *on);
    let rect = Rect::from_min_size(pos2(place.right() - 54.0, place.center().y - 15.0), vec2(54.0, 30.0));
    ui.painter().rect_filled(rect, 15, theme::mix(LINE, RED, at));
    let x = egui::lerp(rect.left() + 15.0..=rect.right() - 15.0, at);
    ui.painter().circle_filled(pos2(x, rect.center().y), 11.0, Color32::WHITE);
    let word = if *on { "On" } else { "Off" };
    ui.painter().text(rect.left_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, word, theme::text(15.0), DIM);
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, name));
    changed
}

/// Where the choice goes next. Buttons go around, and arrows stop at both ends.
fn next(at: usize, count: usize, by: i32, goes_around: bool) -> usize {
    let to = at as i32 + by;
    if goes_around { to.rem_euclid(count as i32) as usize } else { to.clamp(0, count as i32 - 1) as usize }
}

/// One of several values. `true` if another one was chosen.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, name: &str, note: &str, now: &mut T, all: &[(T, &str)]) -> bool {
    let (response, place) = row(ui, name, note);
    let known = all.iter().position(|v| v.0 == *now);
    // Next to the usual one if somebody wrote another number into the file.
    let at = known.unwrap_or(all.len() / 2);
    let mut to = next(at, all.len(), presses(ui, &response, Key::ArrowRight) - presses(ui, &response, Key::ArrowLeft), false);
    let middle = Rect::from_min_max(pos2(place.right() - 210.0, place.top()), place.max);
    let mut is_used = false;
    for (by, sign) in [(-1, "◀"), (1, "▶")] {
        let x = if by < 0 { middle.left() } else { middle.right() - 40.0 };
        let rect = Rect::from_min_size(pos2(x, middle.top()), vec2(40.0, middle.height()));
        // Gamepads use the row itself.
        let arrow = ui.interact(rect, response.id.with(by), Sense::CLICK);
        let is_end = next(at, all.len(), by, false) == at;
        let color = if is_end { LINE } else if arrow.hovered() || response.has_focus() { RED } else { DIM };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, sign, theme::text(16.0), color);
        if arrow.clicked() {
            (to, is_used) = (next(at, all.len(), by, false), true);
        }
    }
    if response.clicked() && !is_used {
        to = next(at, all.len(), 1, true);
    }
    let value = if known.is_some() || to != at { all[to].1 } else { "Your own" };
    ui.painter().text(middle.center(), Align2::CENTER_CENTER, value, theme::title(18.0), TEXT);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, format!("{name}: {value}")));
    if to != at {
        *now = all[to].0;
    }
    to != at
}

/// A number up to `most`, in percent. `true` if it was changed.
pub fn slider(ui: &mut Ui, name: &str, note: &str, now: &mut u32, most: u32) -> bool {
    const STEP: i32 = 5;
    let (response, place) = row(ui, name, note);
    let before = *now;
    let by = presses(ui, &response, Key::ArrowRight) - presses(ui, &response, Key::ArrowLeft);
    if by != 0 {
        // Numbers that the mouse left between two steps go to the next one.
        let (at, step) = (*now as i32, STEP * by.signum());
        let first = if by > 0 { at.div_euclid(STEP) * STEP } else { (at + STEP - 1).div_euclid(STEP) * STEP };
        *now = (first + step * by.abs()).clamp(0, most as i32) as u32;
    }
    let number = 58.0;
    let bar = Rect::from_min_max(pos2(place.left(), place.center().y - 3.0), pos2(place.right() - number, place.center().y + 3.0));
    let drag = ui.interact(bar.expand2(vec2(10.0, 16.0)), response.id.with("bar"), Sense::CLICK | Sense::DRAG);
    if let Some(at) = drag.interact_pointer_pos().filter(|_| drag.is_pointer_button_down_on() || drag.dragged()) {
        *now = (((at.x - bar.left()) / bar.width()).clamp(0.0, 1.0) * most as f32).round() as u32;
    }
    let part = *now as f32 / most as f32;
    let full = Rect::from_min_max(bar.min, pos2(egui::lerp(bar.x_range(), part), bar.bottom()));
    let is_here = response.has_focus() || drag.hovered() || drag.dragged();
    ui.painter().rect_filled(bar, 3, LINE);
    ui.painter().rect_filled(full, 3, RED);
    ui.painter().circle_filled(full.right_center(), if is_here { 11.0 } else { 9.0 }, Color32::WHITE);
    ui.painter().text(place.right_center(), Align2::RIGHT_CENTER, format!("{now} %"), theme::title(17.0), TEXT);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, format!("{name}: {now}")));
    *now != before
}

/// The keys that work here, at the bottom of a page.
pub fn hints(ui: &mut Ui, all: &[(&str, &str)]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    let mut x = rect.left() + 4.0;
    for (key, does) in all {
        let key = ui.painter().layout_no_wrap((*key).into(), theme::title(13.0), TEXT);
        let place = Rect::from_min_size(pos2(x, rect.center().y - 11.0), vec2((key.size().x + 14.0).max(22.0), 22.0));
        ui.painter().rect_filled(place, 11, LINE);
        ui.painter().galley(place.center() - key.size() / 2.0, key, TEXT);
        let text = ui.painter().layout_no_wrap((*does).into(), theme::text(13.5), DIM);
        ui.painter().galley(pos2(place.right() + 7.0, rect.center().y - text.size().y / 2.0), text.clone(), DIM);
        x = place.right() + 25.0 + text.size().x;
    }
}

#[test]
fn choices_stop_or_go_around() {
    assert_eq!((next(2, 3, 1, false), next(2, 3, 1, true), next(0, 3, -1, false)), (2, 0, 0));
}

#[test]
fn rows_work_without_a_mouse() {
    let context = theme::context();
    let (mut on, mut number, mut value) = (false, 52, 1);
    let mut press = |key: Key| {
        let event = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0));
        let input = egui::RawInput { focused: true, events: vec![event(true), event(false)], screen_rect: Some(screen), ..Default::default() };
        let _ = context.run(input, |c| {
            egui::CentralPanel::default().show(c, |ui| {
                switch(ui, "Switch", "", &mut on);
                slider(ui, "Number", "With a note", &mut number, 100);
                choice(ui, "Value", "", &mut value, &[(1, "one"), (2, "two"), (3, "three")]);
            });
        });
        (on, number, value)
    };
    focus_first(&context);
    press(Key::F35);
    assert_eq!(press(Key::Enter), (true, 52, 1));
    assert_eq!(press(Key::ArrowLeft), (false, 52, 1));
    press(Key::ArrowDown);
    assert_eq!(press(Key::ArrowRight), (false, 55, 1));
    assert_eq!(press(Key::ArrowLeft), (false, 50, 1), "left and right never leave a row");
    press(Key::ArrowDown);
    assert_eq!(press(Key::ArrowLeft), (false, 50, 1));
    press(Key::ArrowRight);
    press(Key::ArrowRight);
    assert_eq!(press(Key::ArrowRight), (false, 50, 3));
    assert_eq!(press(Key::Enter), (false, 50, 1));
}
