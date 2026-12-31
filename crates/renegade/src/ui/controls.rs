// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/controls.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! The page where buttons of the console get their keys. It shows what is pressed right now.

use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use gilrs::Button;
use renegadekernel::Motion;
use winit::keyboard::KeyCode;

use crate::input::{key_name, pad_name, Bindings, Control, Pad};
use crate::ui::theme::{self, Look, DARK_RED, DIM, LINE, RAISED, RED, TEXT};
use crate::ui::{rows, tryout};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Key,
    Pad,
}

#[derive(Default)]
pub struct Controls {
    /// Whatever is pressed is only shown, and does nothing else.
    pub is_trying: bool,
    /// What gets the next key or button.
    waiting: Option<(Control, Kind)>,
    /// What was clicked in the picture, which the list then shows.
    shown: Option<Control>,
    posture: tryout::Posture,
    /// How strongly somebody wants to feel the heavy and the light motor.
    pub shake: Option<[f32; 2]>,
}

/// What is held now.
pub struct Held<'a> {
    pub keys: &'a [KeyCode],
    pub pad: &'a Pad,
    pub motion: Motion,
    /// How long the button for going back is held, from 0 to 1.
    pub leaving: f32,
}

impl Controls {
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Takes a key if one was asked for. `Some(true)` if that changed something.
    pub fn key(&mut self, bindings: &mut Bindings, key: KeyCode) -> Option<bool> {
        let (control, kind) = self.waiting?;
        if key == KeyCode::Escape {
            self.waiting = None;
            return Some(false);
        }
        if kind != Kind::Key {
            return Some(false);
        }
        self.waiting = None;
        bindings.set_key(control, key);
        Some(true)
    }

    pub fn button(&mut self, bindings: &mut Bindings, button: Button) -> Option<bool> {
        let (control, kind) = self.waiting?;
        if kind != Kind::Pad || button == Button::Unknown {
            return Some(false);
        }
        self.waiting = None;
        bindings.set_pad(control, button);
        Some(true)
    }

    /// `true` if something was changed.
    pub fn show(&mut self, ui: &mut Ui, bindings: &mut Bindings, held: &Held) -> bool {
        const LIST: f32 = 452.0;
        const LEAST: f32 = 300.0;
        const GAP: f32 = 34.0;
        let mut changed = false;
        let space = ui.available_rect_before_wrap();
        let picture = space.width() - LIST - GAP;
        let list = if picture >= LEAST {
            let left = Rect::from_min_size(space.min, vec2(picture, space.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| changed |= self.side(ui, bindings, held));
            Rect::from_min_max(pos2(left.right() + GAP, space.top()), space.max)
        } else {
            space
        };
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                self.list(ui, bindings, held);
                theme::keep_focus_visible(ui);
            });
        });
        ui.allocate_rect(space, Sense::hover());
        changed
    }

    fn side(&mut self, ui: &mut Ui, bindings: &mut Bindings, held: &Held) -> bool {
        let mut changed = false;
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, (width * 0.66).min(ui.available_height() - 210.0).max(120.0)), Sense::hover());
        if let Some(control) = draw_pad(ui, rect, self.shown, |c| bindings.is_held(c, held.keys, held.pad)) {
            self.shown = Some(control);
        }
        let (name, color) = match &held.pad.name {
            Some(name) => (format!("{name} is connected"), TEXT),
            None => ("No gamepad is connected. Plug one in at any time.".into(), DIM),
        };
        ui.vertical_centered(|ui| ui.label(RichText::new(name).color(color)));
        let (hint, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
        let trying = "Nothing you press now does anything else. Hold B or press Esc to stop.";
        let text = if self.is_trying { trying } else { "What you press lights up." };
        let text = ui.painter().layout(text.into(), theme::text(13.5), DIM, width);
        let at = hint.center_top() - vec2(text.size().x / 2.0, 0.0);
        let line = Rect::from_center_size(hint.center_bottom() + vec2(0.0, 2.0), vec2(220.0, 3.0));
        ui.painter().galley(at, text, DIM);
        if held.leaving > 0.0 {
            ui.painter().rect_filled(line, 1.5, LINE);
            let part = Rect::from_min_size(line.min, vec2(line.width() * held.leaving.min(1.0), 3.0));
            ui.painter().rect_filled(part, 1.5, RED);
        }
        ui.add_space(14.0);
        changed |= rows::slider(ui, "Dead zone", "", &mut bindings.dead_zone, 50);
        ui.add_space(4.0);
        if theme::button(ui, "Use the original buttons", theme::PLAIN).clicked() {
            *bindings = Bindings::default();
            changed = true;
        }
        changed
    }

    fn list(&mut self, ui: &mut Ui, bindings: &Bindings, held: &Held) {
        const ROW: f32 = 48.0;
        const CHIP: f32 = 128.0;
        let name = if self.is_trying { "Hold B to stop" } else { "Try all buttons" };
        let button = theme::button(ui, name, if self.is_trying { theme::STRONG } else { theme::PLAIN });
        rows::take_focus(ui, &button);
        self.is_trying |= button.clicked();
        ui.add_space(6.0);
        self.shake = tryout::show(ui, &mut self.posture, held.motion).or(self.shake);
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        let columns = |rect: Rect| {
            let chip = |i: f32| {
                let x = rect.right() - 14.0 - (CHIP + 8.0) * i - CHIP;
                Rect::from_min_size(pos2(x, rect.center().y - 18.0), vec2(CHIP, 36.0))
            };
            (chip(1.0), chip(0.0))
        };
        let (top, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
        let (keys, pads) = columns(top);
        for (rect, name) in [(keys, "Keyboard"), (pads, "Gamepad")] {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, theme::text(13.0), DIM);
        }
        for control in Control::ALL {
            let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
            if self.shown == Some(control) {
                ui.painter().rect_stroke(rect.shrink(1.0), 9, Stroke::new(1.5, RED), StrokeKind::Inside);
            }
            let is_held = bindings.is_held(control, held.keys, held.pad);
            let lit = ui.ctx().animate_bool(row.id, is_held);
            ui.painter().rect_filled(rect, 9, theme::mix(Color32::from_black_alpha(70), DARK_RED, lit));
            ui.painter().text(rect.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, control.name(), theme::text(15.0), TEXT);
            let (keys, pads) = columns(rect);
            let key = bindings.keys.get(&control).map(|&k| key_name(k));
            let button = bindings.pad.get(&control).map(|&b| pad_name(b).to_string());
            self.chip(ui, keys, control, Kind::Key, key);
            if control.is_direction() {
                ui.painter().text(pads.center(), Align2::CENTER_CENTER, "Stick", theme::text(14.0), DIM);
            } else {
                self.chip(ui, pads, control, Kind::Pad, button);
            }
        }
        if let Some(control) = self.shown.take() {
            // Only for this once, or nobody could scroll away again.
            let row = Control::ALL.iter().position(|&c| c == control).unwrap_or(0) as f32;
            let y = top.bottom() + 2.0 + row * (ROW + 2.0);
            ui.scroll_to_rect(Rect::from_x_y_ranges(top.x_range(), y..=y + ROW), Some(egui::Align::Center));
            if self.waiting.is_none() {
                self.waiting = Some((control, if held.pad.name.is_some() && !control.is_direction() { Kind::Pad } else { Kind::Key }));
            }
        }
    }

    fn chip(&mut self, ui: &mut Ui, rect: Rect, control: Control, kind: Kind, name: Option<String>) {
        let response = ui.interact(rect, ui.id().with(("chip", control, kind as u8)), Sense::click());
        let is_waiting = self.waiting == Some((control, kind));
        if response.clicked() {
            self.waiting = (!is_waiting).then_some((control, kind));
        }
        let rest = Look { radius: 9, ..theme::PLAIN };
        let rect = theme::paint_button(ui, &response, if is_waiting { theme::STRONG } else { rest });
        let (text, color) = match name {
            _ if is_waiting => (if kind == Kind::Key { "Press a key" } else { "Press a button" }.to_string(), Color32::WHITE),
            Some(name) => (name, TEXT),
            None => ("None".into(), DIM),
        };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, theme::text(14.0), color);
    }
}

/// Draws a controller, with everything that is held lit up. Returns what was clicked.
fn draw_pad(ui: &mut Ui, space: Rect, shown: Option<Control>, held: impl Fn(Control) -> bool) -> Option<Control> {
    use Control::*;
    // In units of a hundredth of the width.
    let unit = (space.width() / 100.0).min(space.height() / 66.0);
    let origin = space.center() - vec2(50.0, 33.0) * unit;
    let at = |x: f32, y: f32| -> Pos2 { origin + vec2(x, y) * unit };
    let area = |x: f32, y: f32, w: f32, h: f32| Rect::from_center_size(at(x, y), vec2(w, h) * unit);
    let mut clicked = None;
    let painter = ui.painter().clone();
    let body = Color32::from_rgb(38, 35, 45);

    let dark = Color32::from_rgb(20, 18, 24);
    let mut button = |rect: Rect, control: Control, label: &str, round: bool, rest: Color32| {
        let response = ui.interact(rect, ui.id().with(("pad", control)), Sense::CLICK);
        if response.clicked() {
            clicked = Some(control);
        }
        let lit = ui.ctx().animate_bool(response.id.with("lit"), held(control));
        let rest = if response.hovered() { theme::mix(rest, TEXT, 0.18) } else { rest };
        let radius = if round { rect.height() / 2.0 } else { rect.height() * 0.28 };
        painter.rect_filled(rect, radius, theme::mix(rest, RED, lit));
        if shown == Some(control) {
            painter.rect_stroke(rect.expand(2.0), radius + 2.0, Stroke::new(2.0, RED), StrokeKind::Outside);
        }
        painter.text(rect.center(), Align2::CENTER_CENTER, label, theme::title(unit * 3.4), TEXT);
    };
    // Shoulders are behind everything else.
    button(area(24.0, 2.6, 16.0, 6.4), ZL, "ZL", false, RAISED);
    button(area(76.0, 2.6, 16.0, 6.4), ZR, "ZR", false, RAISED);
    button(area(24.0, 9.6, 22.0, 5.6), L, "L", false, LINE);
    button(area(76.0, 9.6, 22.0, 5.6), R, "R", false, LINE);
    // The grips get narrower towards their round ends.
    for side in [-1.0, 1.0] {
        for i in 0..=40 {
            let t = i as f32 / 40.0;
            let (x, y) = (50.0 + side * (31.5 + 7.5 * t - 3.5 * t * t), 32.0 + 24.0 * t);
            painter.circle_filled(at(x, y), unit * (12.5 - 5.0 * t), body);
        }
    }
    painter.rect_filled(area(50.0, 30.5, 84.0, 35.0), unit * 14.0, body);

    for (x, y, [up, down, left, right], press) in [
        (22.0, 26.0, [LeftUp, LeftDown, LeftLeft, LeftRight], LeftStick),
        (64.0, 40.0, [RightUp, RightDown, RightLeft, RightRight], RightStick),
    ] {
        painter.circle_filled(at(x, y), unit * 8.8, dark);
        let tilt = |more: Control, less: Control| held(more) as i32 as f32 - held(less) as i32 as f32;
        let (dx, dy) = (tilt(right, left) * 2.4, tilt(down, up) * 2.4);
        button(area(x + dx, y + dy, 11.0, 11.0), press, "", true, LINE);
        for (control, dx, dy) in [(up, 0.0, -7.0), (down, 0.0, 7.0), (left, -7.0, 0.0), (right, 7.0, 0.0)] {
            let size = if dx == 0.0 { (5.0, 1.8) } else { (1.8, 5.0) };
            button(area(x + dx, y + dy, size.0, size.1), control, "", false, RAISED);
        }
    }
    for (control, label, dx, dy) in [(X, "X", 0.0, -6.2), (B, "B", 0.0, 6.2), (Y, "Y", -6.2, 0.0), (A, "A", 6.2, 0.0)] {
        button(area(78.0 + dx, 26.0 + dy, 7.4, 7.4), control, label, true, dark);
    }
    for (control, dx, dy) in [(Up, 0.0, -4.8), (Down, 0.0, 4.8), (Left, -4.8, 0.0), (Right, 4.8, 0.0)] {
        button(area(37.0 + dx, 40.0 + dy, 4.8, 4.8), control, "", false, dark);
    }
    button(area(41.0, 21.0, 5.0, 5.0), Minus, "−", true, dark);
    button(area(59.0, 21.0, 5.0, 5.0), Plus, "+", true, dark);
    clicked
}
