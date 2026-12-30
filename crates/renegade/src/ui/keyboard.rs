// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/keyboard.rs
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

//! The keyboard on the screen, for when a program wants a text. It works with a gamepad, a real keyboard, a mouse and
//! fingers, all at once.

use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind};
use gilrs::Button;
use renegadekernel::{KeyboardKind, Question};
use winit::keyboard::KeyCode;

use crate::input::{pad_name, Bindings, Control, Pad};
use crate::ui::theme::{self, DIM, LINE, PANEL, RAISED, RED, TEXT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Key {
    Letter(char),
    Shift,
    /// Between letters and signs.
    Signs,
    Space,
    Line,
    Delete,
    Left,
    Right,
    Cancel,
    Done,
}

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop@/", "asdfghjkl'!:", "zxcvbnm,.?"];
const SIGNS: [&str; 4] = ["!\"#$%&()=+", "[]{}<>*^~|\\_", "éèêàçñüöäßøå", "-;`£€¥¿¡§°"];
/// How wide a row is, counted in letters.
const WIDTH: f32 = 12.0;

/// Which key, by row and place.
type Place = (usize, usize);

pub struct Keyboard {
    question: Question,
    text: Vec<char>,
    cursor: usize,
    /// Capital letters, for one letter or until it is turned off.
    shift: bool,
    locked: bool,
    has_signs: bool,
    chosen: Place,
    /// Where the pointer goes back to when it moves up and down past wide keys.
    column: f32,
    /// What a gamepad holds, and when it acts again.
    held: Option<(Control, Instant)>,
    since: Instant,
    /// When and why the last letter was refused, for a shake.
    refused: Option<Instant>,
    answer: Option<Option<String>>,
}

impl Keyboard {
    pub fn new(question: Question) -> Keyboard {
        let text: Vec<char> = question.text.chars().collect();
        let mut keyboard = Keyboard {
            cursor: text.len(),
            // Names start with a capital letter.
            shift: text.is_empty() && !question.is_secret,
            text,
            locked: false,
            has_signs: false,
            chosen: (1, 0),
            column: 0.5,
            held: None,
            since: Instant::now(),
            refused: None,
            answer: None,
            question,
        };
        if keyboard.question.kind != KeyboardKind::Letters {
            (keyboard.chosen, keyboard.column) = ((1, 1), 1.5);
        }
        keyboard
    }

    /// What was typed once it is done, and nothing in it if it was cancelled.
    pub fn answer(&mut self) -> Option<Option<String>> {
        self.answer.take()
    }

    /// Rows of keys, each with its width.
    fn rows(&self) -> Vec<Vec<(Key, f32)>> {
        let row = |letters: &str| letters.chars().map(|c| (Key::Letter(c), 1.0)).collect::<Vec<_>>();
        if let KeyboardKind::Numbers([left, right]) = self.question.kind {
            let mut rows: Vec<_> = ["123", "456", "789"].map(row).into();
            let extra = |c: Option<char>| c.map(|c| (Key::Letter(c), 1.0));
            rows.push([extra(left), Some((Key::Letter('0'), 1.0)), extra(right)].into_iter().flatten().collect());
            rows[0].push((Key::Delete, 1.6));
            rows[1].push((Key::Cancel, 1.6));
            rows[2].push((Key::Done, 1.6));
            return rows;
        }
        let mut rows: Vec<_> = if self.has_signs { SIGNS } else { LETTERS }.map(row).into();
        rows[0].push((Key::Delete, 2.0));
        rows[3].insert(0, (Key::Shift, 2.0));
        let space = if self.question.has_lines { 2.5 } else { 4.0 };
        let mut last = vec![(Key::Signs, 1.5), (Key::Space, space)];
        if self.question.has_lines {
            last.push((Key::Line, 1.5));
        }
        last.extend([(Key::Left, 1.0), (Key::Right, 1.0), (Key::Cancel, 2.0), (Key::Done, 2.5)]);
        rows.push(last);
        rows
    }

    fn length(&self) -> usize {
        self.text.iter().map(|c| c.len_utf16()).sum()
    }

    fn insert(&mut self, c: char) {
        let fits = match self.question.kind {
            KeyboardKind::Letters => true,
            KeyboardKind::Numbers(extra) => c.is_ascii_digit() || extra.contains(&Some(c)),
        };
        if !fits || self.length() + c.len_utf16() > self.question.most {
            self.refused = Some(Instant::now());
            return;
        }
        self.text.insert(self.cursor, c);
        self.cursor += 1;
        self.question.problem = None;
    }

    fn act(&mut self, key: Key) {
        match key {
            Key::Letter(c) => {
                let mut upper = c.to_uppercase();
                // Some letters become two.
                let c = if self.shift && upper.len() == 1 { upper.next().unwrap_or(c) } else { c };
                self.insert(c);
                self.shift = self.locked;
            }
            // Once for one letter, twice to keep it.
            Key::Shift => (self.shift, self.locked) = (!self.locked, self.shift && !self.locked),
            Key::Signs => self.has_signs ^= true,
            Key::Space => self.insert(' '),
            Key::Line if self.question.has_lines => self.insert('\n'),
            Key::Line => {}
            Key::Delete if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.cursor);
            }
            Key::Delete => {}
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(self.text.len()),
            Key::Cancel => self.answer = Some(None),
            Key::Done if self.length() < self.question.least => self.refused = Some(Instant::now()),
            Key::Done => self.answer = Some(Some(self.text.iter().collect())),
        }
    }

    /// A key of a real keyboard, and what it types.
    pub fn key(&mut self, key: KeyCode, typed: Option<&str>) {
        match key {
            KeyCode::Escape => self.act(Key::Cancel),
            KeyCode::Enter | KeyCode::NumpadEnter => self.act(Key::Done),
            KeyCode::Backspace => self.act(Key::Delete),
            KeyCode::Delete if self.cursor < self.text.len() => drop(self.text.remove(self.cursor)),
            KeyCode::ArrowLeft => self.act(Key::Left),
            KeyCode::ArrowRight => self.act(Key::Right),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => typed.into_iter().flat_map(str::chars).filter(|c| !c.is_control()).for_each(|c| self.insert(c)),
        }
    }

    /// A button of a gamepad that was just pressed.
    pub fn button(&mut self, bindings: &Bindings, button: Button) {
        let is = |control| bindings.pad.get(&control) == Some(&button);
        match button {
            Button::Start => self.act(Key::Done),
            Button::LeftTrigger => self.act(Key::Left),
            Button::RightTrigger => self.act(Key::Right),
            Button::LeftThumb => self.act(Key::Shift),
            _ if is(Control::A) => {
                let (row, place) = self.chosen;
                let key = self.rows()[row][place].0;
                self.act(key);
            }
            _ if is(Control::X) => self.act(Key::Cancel),
            _ if is(Control::Y) => self.act(Key::Space),
            // Directions and deleting go on while they are held.
            _ => {}
        }
    }

    /// Follows what a gamepad holds. Returns whether it has to look again soon.
    fn hold(&mut self, bindings: &Bindings, pad: &Pad) -> bool {
        const FAR: f32 = 0.5;
        const FIRST: Duration = Duration::from_millis(380);
        const NEXT: Duration = Duration::from_millis(85);
        let [x, y, ..] = pad.axes;
        let is_down = |button| pad.buttons.contains(&button);
        let deletes = bindings.pad.get(&Control::B).is_some_and(|&b| is_down(b));
        let now = [
            (Control::Up, is_down(Button::DPadUp) || y > FAR && y.abs() > x.abs()),
            (Control::Down, is_down(Button::DPadDown) || y < -FAR && y.abs() > x.abs()),
            (Control::Left, is_down(Button::DPadLeft) || x < -FAR && x.abs() >= y.abs()),
            (Control::Right, is_down(Button::DPadRight) || x > FAR && x.abs() >= y.abs()),
            (Control::B, deletes),
        ];
        let Some(control) = now.iter().find(|c| c.1).map(|c| c.0) else {
            self.held = None;
            return false;
        };
        let wait = match self.held {
            Some((held, next)) if held == control && Instant::now() < next => return true,
            Some((held, _)) if held == control => NEXT,
            _ => FIRST,
        };
        self.held = Some((control, Instant::now() + wait));
        match control {
            Control::Up => self.go(0, -1),
            Control::Down => self.go(0, 1),
            Control::Left => self.go(-1, 0),
            Control::Right => self.go(1, 0),
            _ => self.act(Key::Delete),
        }
        true
    }

    /// Chooses another key, and goes on at the other side at the end.
    fn go(&mut self, x: isize, y: isize) {
        let rows = self.rows();
        let (row, place) = self.chosen;
        let middle = |row: &[(Key, f32)], place: usize| row[..place].iter().map(|k| k.1).sum::<f32>() + row[place].1 / 2.0;
        if y == 0 {
            let count = rows[row].len() as isize;
            self.chosen.1 = (place as isize + x).rem_euclid(count) as usize;
            self.column = middle(&rows[row], self.chosen.1);
            return;
        }
        let row = (row as isize + y).rem_euclid(rows.len() as isize) as usize;
        let far = |&place: &usize| ((middle(&rows[row], place) - self.column).abs() * 100.0) as u32;
        self.chosen = (row, (0..rows[row].len()).min_by_key(far).unwrap_or(0));
    }

    /// Draws it, and does what was clicked.
    pub fn show(&mut self, context: &egui::Context, bindings: &Bindings, pad: &Pad) {
        if self.hold(bindings, pad) {
            context.request_repaint_after(Duration::from_millis(15));
        }
        let shown = theme::ease_out(self.since.elapsed().as_secs_f32() / 0.25);
        if shown < 1.0 {
            context.request_repaint();
        }
        let screen = context.screen_rect();
        let below = context.layer_painter(egui::LayerId::new(egui::Order::Background, "keyboard shade".into()));
        below.rect_filled(screen, 0.0, Color32::from_black_alpha((150.0 * shown) as u8));
        let is_letters = self.question.kind == KeyboardKind::Letters;
        let units = if is_letters { WIDTH } else { 4.6 };
        // As large as fits, with room above for the text.
        let unit = ((screen.width() - 72.0) / units).min((screen.height() - 200.0) / 5.6).clamp(20.0, 72.0);
        let width = unit * units;
        let area = egui::Area::new("keyboard".into()).order(egui::Order::Foreground);
        area.anchor(Align2::CENTER_BOTTOM, [0.0, -14.0 + 60.0 * (1.0 - shown)]).show(context, |ui| {
            ui.multiply_opacity(shown);
            let frame = Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(18);
            frame.inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.set_width(width);
                self.show_text(ui, width);
                ui.add_space(8.0);
                self.show_keys(ui, unit);
                ui.add_space(2.0);
                let name = |control: Control| bindings.pad.get(&control).map_or("?", |&b| pad_name(b));
                if pad.name.is_some() && is_letters {
                    let hint = format!(
                        "{} types    {} deletes    {} space    {} cancels    Start is done    Left stick: capitals",
                        name(Control::A),
                        name(Control::B),
                        name(Control::Y),
                        name(Control::X)
                    );
                    ui.vertical_centered(|ui| ui.label(RichText::new(hint).color(DIM).size(12.5)));
                }
            });
        });
    }

    fn show_text(&mut self, ui: &mut egui::Ui, width: f32) {
        const SHAKE: f32 = 0.35;
        let q = &self.question;
        if !q.title.is_empty() {
            ui.label(RichText::new(&q.title).font(theme::title(21.0)));
        }
        if !q.note.is_empty() {
            ui.label(RichText::new(&q.note).color(DIM));
        }
        let (rect, _) = ui.allocate_exact_size(vec2(width, 46.0), Sense::hover());
        let mut rect = rect;
        let mut edge = LINE;
        if let Some(t) = self.refused.map(|s| s.elapsed().as_secs_f32() / SHAKE).filter(|&t| t < 1.0) {
            rect = rect.translate(vec2((t * 28.0).sin() * 7.0 * (1.0 - t), 0.0));
            edge = RED;
            ui.ctx().request_repaint();
        }
        let painter = ui.painter().with_clip_rect(rect.expand(1.0));
        painter.rect_filled(rect, 10, RAISED);
        painter.rect_stroke(rect, 10, Stroke::new(1.0, edge), StrokeKind::Inside);
        let count = format!("{} / {}", self.length(), q.most);
        let count = painter.text(rect.right_center() - vec2(14.0, 0.0), Align2::RIGHT_CENTER, count, theme::text(13.0), DIM);
        let shown = |letters: &[char]| -> String {
            letters.iter().map(|&c| if q.is_secret { '•' } else if c == '\n' { '¶' } else { c }).collect()
        };
        let font = theme::text(21.0);
        let layout = |text: String, color| painter.layout_no_wrap(text, font.clone(), color);
        let before = layout(shown(&self.text[..self.cursor]), TEXT);
        let all = layout(shown(&self.text), TEXT);
        // The cursor always stays in sight.
        let room = Rect::from_min_max(rect.min + vec2(14.0, 0.0), pos2(count.left() - 12.0, rect.bottom()));
        let start = room.left() - (before.size().x - room.width() + 4.0).max(0.0);
        let inside = painter.with_clip_rect(room.expand2(vec2(2.0, 0.0)));
        let height = |size: f32| rect.center().y - size / 2.0;
        if self.text.is_empty() {
            let guide = layout(q.guide.clone(), DIM.gamma_multiply(0.7));
            inside.galley(pos2(start + 4.0, height(guide.size().y)), guide, DIM);
        }
        let x = start + before.size().x + 1.0;
        inside.galley(pos2(start, height(all.size().y)), all, TEXT);
        if ui.input(|i| i.time) % 1.0 < 0.55 {
            inside.line_segment([pos2(x, rect.top() + 10.0), pos2(x, rect.bottom() - 10.0)], Stroke::new(2.0, RED));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        if let Some(problem) = &q.problem {
            ui.label(RichText::new(if problem.is_empty() { "Try another text" } else { problem }).color(RED));
        } else if self.length() < q.least {
            ui.label(RichText::new(format!("At least {} letters", q.least)).color(DIM).size(13.0));
        }
    }

    fn show_keys(&mut self, ui: &mut egui::Ui, unit: f32) {
        const GAP: f32 = 6.0;
        let rows = self.rows();
        let height = unit * 0.82;
        let units = rows.iter().map(|r| r.iter().map(|k| k.1).sum::<f32>()).fold(0.0, f32::max);
        let (all, _) = ui.allocate_exact_size(vec2(unit * units, height * rows.len() as f32), Sense::hover());
        let mut clicked = None;
        for (i, row) in rows.iter().enumerate() {
            let mut x = all.left();
            for (j, &(key, width)) in row.iter().enumerate() {
                let place = Rect::from_min_size(Pos2::new(x, all.top() + i as f32 * height), vec2(width * unit, height));
                x += width * unit;
                let response = ui.interact(place.shrink(GAP / 2.0), ui.id().with(("key", i, j)), Sense::click());
                if response.clicked() {
                    clicked = Some((key, (i, j)));
                }
                let is_on = key == Key::Shift && self.shift || key == Key::Signs && self.has_signs;
                let look = match key {
                    Key::Done => theme::STRONG,
                    _ if is_on => theme::CHOSEN,
                    _ => theme::PLAIN,
                };
                let face = theme::paint_button(ui, &response, look);
                if self.chosen == (i, j) {
                    theme::focus_ring(ui.painter(), response.rect.shrink(1.0), look.radius);
                }
                let (name, size) = self.name(key);
                let font = theme::text((unit * size).min(place.width() * 0.62));
                ui.painter().text(face.center(), Align2::CENTER_CENTER, &name, font, look.text);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
            }
        }
        if let Some((key, place)) = clicked {
            self.chosen = place;
            self.act(key);
        }
    }

    /// What is on a key, and how large.
    fn name(&self, key: Key) -> (String, f32) {
        let word = |word: &str| (word.to_string(), 0.26);
        match key {
            Key::Letter(c) if self.shift && c.to_uppercase().len() == 1 => (c.to_uppercase().collect(), 0.36),
            Key::Letter(c) => (c.into(), 0.36),
            Key::Shift if self.locked => word("SHIFT"),
            Key::Shift => word("Shift"),
            Key::Signs => word(if self.has_signs { "abc" } else { "#+é" }),
            Key::Space => word("Space"),
            Key::Line => word("New line"),
            Key::Delete => word("Delete"),
            Key::Left => ("<".into(), 0.36),
            Key::Right => (">".into(), 0.36),
            Key::Cancel => word("Cancel"),
            Key::Done if self.question.done.is_empty() => word("OK"),
            Key::Done => word(&self.question.done),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keyboard(question: Question) -> Keyboard {
        Keyboard::new(Question { most: 8, ..question })
    }

    fn hold(k: &mut Keyboard, button: Button) {
        let pad = Pad { buttons: vec![button], ..Pad::default() };
        k.hold(&Bindings::default(), &pad);
        k.hold(&Bindings::default(), &Pad::default());
    }

    #[test]
    fn real_keys_type() {
        let mut k = keyboard(Question::default());
        for (key, typed) in [(KeyCode::KeyR, "R"), (KeyCode::KeyD, "d"), (KeyCode::KeyE, "é")] {
            k.key(key, Some(typed));
        }
        k.key(KeyCode::ArrowLeft, None);
        k.key(KeyCode::Backspace, Some("\u{8}"));
        k.key(KeyCode::KeyE, Some("e"));
        k.key(KeyCode::Enter, Some("\r"));
        assert_eq!(k.answer(), Some(Some("Reé".into())));
        assert_eq!(k.answer(), None);
        k.key(KeyCode::Escape, None);
        assert_eq!(k.answer(), Some(None));
    }

    #[test]
    fn gamepads_reach_every_key_and_type() {
        let bindings = Bindings::default();
        let a = bindings.pad[&Control::A];
        let mut k = keyboard(Question::default());
        // The first letter is a capital one. Then one to the right, and one down.
        k.button(&bindings, a);
        hold(&mut k, Button::DPadRight);
        k.button(&bindings, a);
        hold(&mut k, Button::DPadDown);
        k.button(&bindings, a);
        k.button(&bindings, Button::Start);
        assert_eq!(k.answer(), Some(Some("Qws".into())));
        for has_lines in [false, true] {
            let mut k = keyboard(Question { has_lines, ..Question::default() });
            let mut seen = std::collections::HashSet::new();
            for _ in 0..k.rows().len() {
                for _ in 0..12 {
                    seen.insert(k.chosen);
                    hold(&mut k, Button::DPadRight);
                }
                hold(&mut k, Button::DPadDown);
            }
            assert_eq!(seen.len(), k.rows().iter().map(Vec::len).sum::<usize>());
            assert!(k.rows().iter().all(|r| r.iter().map(|x| x.1).sum::<f32>() == WIDTH));
        }
    }

    #[test]
    fn limits_hold() {
        let kind = KeyboardKind::Numbers([Some('.'), None]);
        let mut k = keyboard(Question { least: 2, kind, ..Question::default() });
        k.key(KeyCode::KeyA, Some("a"));
        k.key(KeyCode::Digit4, Some("4"));
        k.key(KeyCode::Enter, None);
        assert_eq!(k.answer(), None, "that is too short");
        "2.1234567".chars().for_each(|c| k.key(KeyCode::Digit1, Some(&c.to_string())));
        k.key(KeyCode::Enter, None);
        assert_eq!(k.answer(), Some(Some("42.12345".into())));
    }
}
