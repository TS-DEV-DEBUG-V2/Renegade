// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/menu.rs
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

//! What is drawn over a running program: the menu that pauses it, how fast it is, and short messages.

use std::time::{Duration, Instant};

use egui::{Align2, Color32, Frame, Margin, RichText, Stroke};

use crate::launch::Speed;
use crate::settings::Settings;
use crate::states::Step;
use crate::ui::controls::{Controls, Held};
use crate::ui::logo::Logo;
use crate::ui::{debug, looks, rows, seats};
use crate::ui::theme::{self, DIM, LINE, PANEL, RED};

const MESSAGE_TIME: Duration = Duration::from_secs(4);
/// Long ones take longer to read.
const LETTER_TIME: Duration = Duration::from_millis(45);

/// Something chosen in the menu, or with a key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wish {
    Menu(bool),
    Fullscreen,
    Picture,
    /// Saves the moment, or goes back to it.
    State(Step),
    Restart,
    Quit,
    /// The settings were changed.
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Settings,
    Controls,
}

#[derive(Default)]
pub struct Menu {
    page: Page,
    pub controls: Controls,
    /// It has just been opened.
    pub is_new: bool,
    /// Nothing is chosen yet for gamepads and arrow keys to start from.
    needs_focus: bool,
    /// The focus is on the page, and not on the buttons at the left.
    is_inside: bool,
    /// Where the window was the last time.
    screen: Option<egui::Rect>,
    since: Option<Instant>,
}

#[derive(Default)]
pub struct Message(Option<(String, Instant)>);

impl Message {
    pub fn tell(&mut self, message: String) {
        self.0 = {
            let time = MESSAGE_TIME.max(LETTER_TIME * message.len() as u32);
            Some((message, Instant::now() + time))
        };
    }

    pub fn is_there(&self) -> bool {
        self.0.is_some()
    }

    pub fn show(&mut self, context: &egui::Context) {
        self.0.take_if(|m| Instant::now() > m.1);
        let Some((message, end)) = &self.0 else { return };
        context.request_repaint_after(end.saturating_duration_since(Instant::now()));
        let area = egui::Area::new("message".into()).anchor(Align2::CENTER_BOTTOM, [0.0, -28.0]);
        area.interactable(false).order(egui::Order::Foreground).show(context, |ui| {
            let frame = Frame::new().fill(PANEL).stroke(Stroke::new(1.0, RED)).corner_radius(12);
            frame.inner_margin(Margin::symmetric(20, 12)).show(ui, |ui| ui.label(RichText::new(message).size(15.5)));
        });
    }
}

/// The speed as a single line.
pub fn speed_text(speed: Speed, made: Option<f32>) -> String {
    // Programs wait while a page is open.
    if speed.rate < 1.0 {
        return "Game waits".into();
    }
    let made = made.map(|m| format!("   shown as {m:.0}")).unwrap_or_default();
    format!("{:.0} FPS{made}   {} % speed", speed.rate, speed.percent)
}

/// `made` is how many pictures are shown in a second if some are made between those of the program.
pub fn show_speed(context: &egui::Context, speed: Speed, made: Option<f32>) {
    let color = match speed.rate {
        r if r >= 55.0 => Color32::from_rgb(110, 230, 140),
        r if r >= 28.0 => Color32::from_rgb(255, 205, 110),
        _ => Color32::from_rgb(255, 110, 100),
    };
    let area = egui::Area::new("speed".into()).anchor(Align2::RIGHT_TOP, [-14.0, 14.0]).interactable(false);
    area.show(context, |ui| {
        Frame::new().fill(PANEL.gamma_multiply(0.85)).corner_radius(9).inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{:.0} FPS", speed.rate)).color(color).font(theme::title(16.0)));
                if let Some(made) = made {
                    ui.label(RichText::new(format!("shown as {made:.0}")).color(DIM).font(theme::title(16.0)));
                }
                ui.label(RichText::new(format!("{} % speed", speed.percent)).color(DIM));
                let rest = format!("{} ms   {} draws", speed.longest.as_millis(), speed.draws);
                ui.label(RichText::new(rest).color(DIM));
            });
        });
    });
}

impl Menu {
    /// Whether keys and buttons are only tried out now.
    pub fn is_testing(&self) -> bool {
        self.page == Page::Controls && self.controls.is_trying
    }

    /// Whether the page for controls is open, which shows how the gamepad is held.
    pub fn shows_controls(&self) -> bool {
        self.page == Page::Controls
    }

    pub fn stop_testing(&mut self, context: &egui::Context) {
        self.controls = Controls::default();
        rows::focus_first(context);
    }

    /// One step back, from the page to the buttons at the left. `false` if it is already there.
    pub fn back(&mut self) -> bool {
        self.needs_focus = self.is_inside;
        std::mem::take(&mut self.is_inside)
    }

    /// `has_library` if there is a launcher to go back to.
    pub fn show(
        &mut self,
        context: &egui::Context,
        logo: &Logo,
        title: &str,
        has_library: bool,
        settings: &mut Settings,
        held: &Held,
    ) -> Vec<Wish> {
        const MARGIN: f32 = 26.0;
        const SIDE: f32 = 236.0;
        let mut wishes = Vec::new();
        let screen = context.screen_rect();
        // The program stays visible, but dark.
        if self.is_new {
            (self.is_new, self.needs_focus, self.since) = (false, true, Some(Instant::now()));
        }
        let shown = theme::ease_out(self.since.map_or(1.0, |s| s.elapsed().as_secs_f32() / 0.2));
        if shown < 1.0 {
            context.request_repaint();
        }
        // Its place comes from its size the last time, which changes with the window.
        if self.screen != Some(screen) {
            self.screen = Some(screen);
            context.request_repaint();
        }
        let below = context.layer_painter(egui::LayerId::new(egui::Order::Background, "shade".into()));
        below.rect_filled(screen, 0.0, Color32::from_black_alpha((185.0 * shown) as u8));
        let size = (screen.size() - egui::Vec2::splat(MARGIN * 2.0)).min(egui::vec2(1180.0, 640.0));
        egui::Area::new("menu".into()).anchor(Align2::CENTER_CENTER, [0.0, 18.0 * (1.0 - shown)]).show(context, |ui| {
            ui.multiply_opacity(shown);
            let frame = Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(18);
            frame.inner_margin(Margin::same(26)).show(ui, |ui| {
                let inner = (size - egui::Vec2::splat(52.0)).max(egui::Vec2::splat(100.0));
                ui.set_min_size(inner);
                ui.set_max_size(inner);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(SIDE.min(inner.x * 0.4));
                        let is_here = side(ui, logo, title, has_library, &mut self.needs_focus, &mut wishes);
                        self.is_inside = !is_here && ui.memory(|m| m.focused().is_some());
                    });
                    ui.add_space(20.0);
                    ui.vertical(|ui| self.page(ui, settings, held, &mut wishes));
                });
            });
        });
        wishes
    }

    fn page(&mut self, ui: &mut egui::Ui, settings: &mut Settings, held: &Held, wishes: &mut Vec<Wish>) {
        // With the shoulder buttons of a gamepad.
        for (key, page) in [(egui::Key::PageUp, Page::Settings), (egui::Key::PageDown, Page::Controls)] {
            if ui.input(|i| i.key_pressed(key)) && self.page != page {
                self.page = page;
                rows::focus_first(ui.ctx());
            }
        }
        ui.horizontal(|ui| {
            for (page, name) in [(Page::Settings, "Settings"), (Page::Controls, "Controls")] {
                let is_here = self.page == page;
                if theme::button(ui, name, if is_here { theme::CHOSEN } else { theme::PLAIN }).clicked() {
                    self.page = page;
                }
            }
        });
        ui.add_space(8.0);
        let mut below = ui.available_rect_before_wrap();
        let hints = below.split_top_bottom_at_y(below.bottom() - 30.0);
        below = hints.0;
        ui.scope_builder(egui::UiBuilder::new().max_rect(hints.1), |ui| {
            let all = [("A", "Choose"), ("◀ ▶", "Change"), ("B", "Back"), ("L  R", "Other page")];
            rows::hints(ui, if held.pad.name.is_some() { &all } else { &[] });
        });
        // Rows that do not fit end above the hints. There is room for the frame of a chosen one at the sides.
        below.max.y -= 6.0;
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(below));
        ui.set_clip_rect(ui.clip_rect().intersect(below.expand2(egui::vec2(12.0, 0.0))));
        let ui = &mut ui;
        let changed = match self.page {
            Page::Settings => {
                let area = egui::ScrollArea::vertical().auto_shrink(false);
                area.show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let changed = while_playing(ui, settings) | debug::show(ui, settings);
                    theme::keep_focus_visible(ui);
                    changed
                })
                .inner
            }
            Page::Controls => self.controls.show(ui, &mut settings.bindings, held),
        };
        if changed {
            wishes.push(Wish::Save);
        }
    }
}

/// `true` if one of these buttons has the focus.
fn side(
    ui: &mut egui::Ui,
    logo: &Logo,
    title: &str,
    has_library: bool,
    needs_focus: &mut bool,
    wishes: &mut Vec<Wish>,
) -> bool {
    let mut is_here = *needs_focus;
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(46.0), egui::Sense::hover());
    logo.paint(ui, rect, Color32::WHITE);
    ui.add_space(4.0);
    ui.add(egui::Label::new(RichText::new(title).font(theme::title(26.0))).truncate());
    ui.label(RichText::new("Paused").color(DIM));
    ui.add_space(12.0);
    let last = if has_library { "Back to the library" } else { "Quit" };
    for (name, key, wish) in [
        ("Resume", "Esc", Wish::Menu(false)),
        ("Save this moment", "F5", Wish::State(Step::Save)),
        ("Load it again", "F9", Wish::State(Step::Load)),
        ("Save a picture", "F12", Wish::Picture),
        ("Full screen", "F11", Wish::Fullscreen),
        ("Restart", "", Wish::Restart),
        (last, "", Wish::Quit),
    ] {
        let is_main = wish == Wish::Menu(false);
        let look = if is_main { theme::STRONG } else { theme::PLAIN };
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 48.0), egui::Sense::hover());
        let response = ui.interact(rect, ui.id().with(name), egui::Sense::click());
        // The first pass only measures, and would lose it again.
        if is_main && *needs_focus && !ui.is_sizing_pass() {
            response.request_focus();
            *needs_focus = false;
        }
        let rect = theme::paint_button(ui, &response, look);
        let at = |x: f32| egui::pos2(x, rect.center().y);
        ui.painter().text(at(rect.left() + 16.0), Align2::LEFT_CENTER, name, theme::text(18.0), look.text);
        let faint = look.text.gamma_multiply(0.55);
        ui.painter().text(at(rect.right() - 16.0), Align2::RIGHT_CENTER, key, theme::text(15.0), faint);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        is_here |= response.has_focus();
        if response.clicked() {
            wishes.push(wish);
        }
    }
    is_here
}

/// The settings that work at once, also while something runs.
pub fn while_playing(ui: &mut egui::Ui, settings: &mut Settings) -> bool {
    let mut changed = rows::slider(ui, "Volume", "", &mut settings.volume, 100);
    changed |= looks::show(ui, settings);
    changed |= rows::switch(ui, "Show the speed", "F3 does the same while you play.", &mut settings.shows_speed);
    let note = "Tells when a game stands still because its shaders are being compiled.";
    changed |= rows::switch(ui, "Show shader compilation", note, &mut settings.shows_shaders);
    let note = "Who plays, saved pictures and controllers, in the corner.";
    changed |= rows::switch(ui, "Show notices", note, &mut settings.shows_notices);
    let note = "How strongly gamepads shake. You can feel it when you change this.";
    changed |= rows::slider(ui, "Vibration", note, &mut settings.rumble, 100);
    changed |= seats::show(ui, settings);
    let note = "Clicks touch the console's screen. A real touchscreen always does.";
    changed |= rows::switch(ui, "Mouse as a finger", note, &mut settings.mouse_touches);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Pad;

    /// Gamepads press the same keys.
    #[test]
    fn arrows_reach_every_button() {
        let context = theme::context();
        let logo = Logo::new(&context);
        let (mut menu, mut settings, pad) = (Menu { is_new: true, ..Menu::default() }, Settings::default(), Pad::default());
        let mut press = |key: Option<egui::Key>| {
            let event = |pressed| egui::Event::Key {
                key: key.unwrap_or(egui::Key::F35),
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            };
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
            let events = vec![event(true), event(false)];
            let input = egui::RawInput { focused: true, events, screen_rect: Some(screen), ..Default::default() };
            let mut wishes = Vec::new();
            let _ = context.run(input, |c| {
                let held = Held { keys: &[], pad: &pad, motion: Default::default(), leaving: 0.0 };
                wishes.extend(menu.show(c, &logo, "Game", true, &mut settings, &held));
            });
            wishes
        };
        // The first pass only finds out where everything is.
        press(None);
        press(None);
        assert_eq!(press(Some(egui::Key::Enter)), [Wish::Menu(false)]);
        for _ in 0..6 {
            assert_eq!(press(Some(egui::Key::ArrowDown)), []);
            press(None);
        }
        assert_eq!(press(Some(egui::Key::Enter)), [Wish::Quit]);
        // The page at the right: every row can be reached and changed, and there is a way back.
        press(Some(egui::Key::PageDown));
        press(Some(egui::Key::PageUp));
        press(None);
        assert_eq!(press(Some(egui::Key::ArrowLeft)), [Wish::Save], "the first row is the volume");
        let mut changes = 0;
        for _ in 0..12 {
            press(Some(egui::Key::ArrowDown));
            press(None);
            changes += press(Some(egui::Key::ArrowRight)).len() + press(Some(egui::Key::ArrowLeft)).len();
        }
        assert!(changes >= 10, "{changes}");
    }
}
