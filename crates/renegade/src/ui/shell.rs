// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell.rs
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

//! The launcher: the start animation, the library, and the pages for controls and settings.

mod extras;
mod favorites;
mod home;
mod options;
mod own;
mod report;
mod saves;
mod storage;

use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use egui::{
    pos2, vec2, Align, Align2, Color32, ColorImage, Context, CornerRadius, Key, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder,
};

use crate::data;
use crate::library::{Cover, Program};
use crate::settings::{Detail, Network, Played, Saved, Settings};
use crate::ui::accounts::{self, Pictures};
use crate::ui::controls::{Controls, Held};
use crate::ui::figures;
use crate::ui::github;
use crate::ui::logo::Logo;
use crate::ui::menu::while_playing;
use crate::ui::scene;
use crate::ui::theme::{self, ease_in, ease_out, DIM, LINE, PANEL, RED, TEXT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Library,
    Controls,
    Miis,
    Settings,
}

const COPYRIGHT: &str = "Copyright 2026 TS-DEV-DEBUG-V2 All rights reserved.";

const PAGES: [(Page, &str); 4] =
    [(Page::Library, "Library"), (Page::Controls, "Controls"), (Page::Miis, "Miis"), (Page::Settings, "Settings")];

/// Something that the rest of the program has to do.
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Play(PathBuf),
    /// Settings were changed.
    Save,
    /// Folders were changed, so programs have to be looked for again.
    Scan,
    ChooseFolder,
    /// For the account with this number.
    ChoosePicture(String),
    ShowFolder(PathBuf),
    /// Use a save for this program.
    BringSave(u64, PathBuf),
    /// Choose one, which is a folder or a file.
    ChooseSave(u64, bool),
    ExportSave(u64),
    /// Choose an update or add-on for this program, which is a folder or a file.
    ChooseExtra(u64, bool),
    /// The same for a mod.
    ChooseMod(u64, bool),
    Quit,
    /// The project on GitHub, in the browser.
    ShowPage,
    /// A page with this address.
    ShowAddress(String),
    Fullscreen,
    /// Light in another color.
    Light([f32; 3]),
    /// A wave from a place, in points.
    Wave(Pos2, f32),
}

struct Entry {
    program: Program,
    cover: Option<TextureHandle>,
    color: [f32; 3],
}

pub struct Shell {
    pub page: Page,
    since_page: Instant,
    pub controls: Controls,
    pub pictures: Pictures,
    figures: figures::Creator,
    github: github::Mark,
    entries: Vec<Entry>,
    is_scanning: bool,
    /// Path of the program that is chosen.
    chosen: Option<PathBuf>,
    search: String,
    /// Seconds since the start, or `None` once the start animation is over.
    boot: Option<f32>,
    has_struck: bool,
    /// When a program was started, while its first picture is not there yet.
    loading: Option<(String, Instant)>,
    /// How many shaders of how many are ready for it.
    pub shaders: (usize, usize),
    /// How many tiles are in a row, for going up and down.
    columns: usize,
    /// The chosen tile has to be brought into view.
    follow: bool,
    home: home::Home,
    /// What is shown about one game.
    options: Option<options::Options>,
    /// The options just opened.
    is_new: bool,
}

/// How long the parts of the start animation take, in seconds.
const MEET: f32 = 0.55;
const HOLD: f32 = 1.05;
const BOOT: f32 = 1.55;

impl Shell {
    pub fn new(animated: bool) -> Shell {
        Shell {
            page: Page::Library,
            since_page: Instant::now(),
            controls: Controls::default(),
            pictures: Pictures::default(),
            figures: figures::Creator::default(),
            github: github::Mark::default(),
            entries: Vec::new(),
            is_scanning: true,
            chosen: None,
            search: String::new(),
            boot: animated.then_some(0.0),
            has_struck: false,
            loading: None,
            shaders: (0, 0),
            columns: 1,
            follow: false,
            home: home::Home::default(),
            options: None,
            is_new: false,
        }
    }

    /// Whether arrows go from one thing to the next. The library moves through its games itself.
    pub fn uses_focus(&self) -> bool {
        self.page != Page::Library || self.options.is_some()
    }

    pub fn is_booting(&self) -> bool {
        self.boot.is_some()
    }

    /// How much of the light is there already, from 0 to 1.
    pub fn reveal(&self) -> f32 {
        self.boot.map_or(1.0, |t| ease_out((t - MEET) / 1.0))
    }

    pub fn skip_boot(&mut self) {
        self.boot = None;
    }

    pub fn scanning(&mut self) {
        self.is_scanning = true;
    }

    /// Shows that a program starts, without the library.
    pub fn start(&mut self, name: String) {
        self.loading = Some((name, Instant::now()));
    }

    /// The program shows its first picture, or did not start.
    pub fn loaded(&mut self) {
        self.loading = None;
    }

    /// Takes what was found, the ones played last first.
    pub fn set_programs(&mut self, context: &Context, programs: Vec<Program>, saved: &Saved) {
        self.is_scanning = false;
        let load = |mut program: Program| {
            let cover = program.cover.take();
            let color = cover.as_ref().map_or_else(|| color_of(&program.name), main_color);
            let cover = cover.map(|c| {
                let image = ColorImage::from_rgba_unmultiplied([c.width, c.height], &c.rgba);
                context.load_texture(program.path.to_string_lossy(), image, TextureOptions::LINEAR)
            });
            Entry { program, cover, color }
        };
        self.entries = programs.into_iter().map(load).collect();
        self.sort(saved);
        if self.current().is_none() {
            self.chosen = self.entries.first().map(|e| e.program.path.clone());
        }
    }

    pub fn sort(&mut self, saved: &Saved) {
        let last = |e: &Entry| saved.played.get(&e.program.path).map_or(0, |p| p.last);
        self.entries.sort_by_cached_key(|e| {
            let is_other = !saved.favorites.contains(&e.program.path);
            (e.program.problem.is_some(), is_other, std::cmp::Reverse(last(e)), e.program.name.to_lowercase())
        });
    }

    fn current(&self) -> Option<&Entry> {
        self.entries.iter().find(|e| Some(&e.program.path) == self.chosen.as_ref())
    }

    pub fn color(&self) -> [f32; 3] {
        self.current().map_or(scene::RED, |e| e.color)
    }

    pub fn show(&mut self, context: &Context, logo: &Logo, saved: &mut Saved, held: &Held) -> Vec<Action> {
        const TOP: f32 = 92.0;
        let mut actions = Vec::new();
        let screen = context.screen_rect();
        if let Some(time) = &mut self.boot {
            // Slow frames, as the first ones are, do not skip any of it.
            *time += context.input(|i| i.unstable_dt).min(0.034);
            context.request_repaint();
            if *time >= MEET && !self.has_struck {
                self.has_struck = true;
                actions.push(Action::Wave(screen.center(), 1.0));
            }
            if *time >= BOOT {
                self.boot = None;
                actions.push(Action::Light(self.color()));
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(context, |ui| {
            if let Some((name, since)) = &self.loading {
                return show_loading(ui, logo, name, since.elapsed().as_secs_f32(), self.shaders);
            }
            let shown = self.boot.map_or(1.0, |t| ease_out((t - HOLD) / (BOOT - HOLD)));
            if shown > 0.0 {
                ui.scope(|ui| {
                    ui.multiply_opacity(shown);
                    self.keys(context, &mut actions);
                    let side = (screen.width() * 0.045).clamp(20.0, 72.0);
                    let inside = screen.shrink2(vec2(side, 0.0));
                    let top = Rect::from_min_size(inside.min, vec2(inside.width(), TOP));
                    ui.scope_builder(UiBuilder::new().max_rect(top), |ui| self.top(ui, logo, saved, held, &mut actions));
                    let page = Rect::from_min_max(pos2(inside.left(), top.bottom()), pos2(inside.right(), inside.bottom() - 16.0));
                    let fade = ease_out(self.since_page.elapsed().as_secs_f32() / 0.28);
                    if fade < 1.0 {
                        context.request_repaint();
                    }
                    ui.multiply_opacity(fade);
                    let page = page.translate(vec2(0.0, 14.0 * (1.0 - fade)));
                    ui.scope_builder(UiBuilder::new().max_rect(page), |ui| match self.page {
                        Page::Library => self.library(ui, saved, held, &mut actions),
                        Page::Controls => {
                            if self.controls.show(ui, &mut saved.settings.bindings, held) {
                                actions.push(Action::Save);
                            }
                        }
                        Page::Miis => {
                            if self.figures.show(ui, &mut self.pictures, &mut saved.settings) {
                                actions.push(Action::Save);
                            }
                        }
                        Page::Settings => show_settings(ui, logo, &mut self.pictures, &mut saved.settings, &mut actions),
                    });
                });
            }
            if self.options.is_some() {
                let area = egui::Area::new("options".into()).fixed_pos(screen.min).constrain(false).order(egui::Order::Middle);
                area.show(context, |ui| {
                    // Nothing below it can be reached with arrows or a gamepad.
                    context.memory_mut(|m| m.set_modal_layer(ui.layer_id()));
                    self.options(ui, saved, &mut actions);
                });
            }
            if let Some(time) = self.boot {
                show_boot(ui, logo, time);
            }
        });
        actions
    }

    pub fn go_to(&mut self, page: Page) {
        if self.page != page {
            (self.page, self.controls, self.since_page) = (page, Controls::default(), Instant::now());
        }
    }

    /// Keys, and what gamepads send as keys.
    fn keys(&mut self, context: &Context, actions: &mut Vec<Action>) {
        if self.controls.is_waiting() || self.options.is_some() {
            return;
        }
        let is_typing = context.wants_keyboard_input();
        let pressed = |key| context.input(|i| i.key_pressed(key));
        let at = PAGES.iter().position(|p| p.0 == self.page).unwrap_or(0);
        if pressed(Key::PageDown) {
            self.go_to(PAGES[(at + 1) % PAGES.len()].0);
        }
        if pressed(Key::PageUp) {
            self.go_to(PAGES[(at + PAGES.len() - 1) % PAGES.len()].0);
        }
        if pressed(Key::Escape) && !is_typing {
            if self.page == Page::Library {
                self.home.shows_all = false;
            }
            self.go_to(Page::Library);
        }
        if self.page != Page::Library {
            return;
        }
        // The gamepad's plus, and a letter for keyboards.
        if (pressed(Key::F10) || pressed(Key::O) && !is_typing) && !self.entries.is_empty() {
            return self.open_options();
        }
        if !self.home.shows_all {
            return self.home_keys(context, actions);
        }
        let list = self.found();
        if list.is_empty() {
            return;
        }
        let place = list.iter().position(|&i| Some(&self.entries[i].program.path) == self.chosen.as_ref());
        let place_now = place.unwrap_or(0) as isize;
        let step = [
            (Key::ArrowRight, 1),
            (Key::ArrowLeft, -1),
            (Key::ArrowDown, self.columns as isize),
            (Key::ArrowUp, -(self.columns as isize)),
        ];
        // While something is typed, left and right belong to the text.
        let usable = |key: Key| !is_typing || matches!(key, Key::ArrowDown | Key::ArrowUp);
        let by: isize = step.iter().filter(|(key, _)| usable(*key) && pressed(*key)).map(|s| s.1).sum();
        let to = place_now + by;
        if by != 0 && (0..list.len() as isize).contains(&to) {
            self.choose(list[to as usize], actions);
            self.follow = true;
        }
        if pressed(Key::Enter) && place.is_some() {
            self.play(actions);
        }
    }

    fn choose(&mut self, index: usize, actions: &mut Vec<Action>) {
        let entry = &self.entries[index];
        if self.chosen.as_ref() != Some(&entry.program.path) {
            self.chosen = Some(entry.program.path.clone());
            actions.push(Action::Light(entry.color));
        }
    }

    fn play(&mut self, actions: &mut Vec<Action>) {
        let Some(program) = self.current().map(|e| &e.program).filter(|p| p.problem.is_none()) else { return };
        actions.push(Action::Play(program.path.clone()));
        self.loading = Some((program.name.clone(), Instant::now()));
    }

    /// The programs that the search leaves.
    fn found(&self) -> Vec<usize> {
        let wanted = self.search.trim().to_lowercase();
        let fits = |e: &Entry| [&e.program.name, &e.program.author].iter().any(|t| t.to_lowercase().contains(&wanted));
        (0..self.entries.len()).filter(|&i| wanted.is_empty() || fits(&self.entries[i])).collect()
    }

    fn top(&mut self, ui: &mut Ui, logo: &Logo, saved: &Saved, held: &Held, actions: &mut Vec<Action>) {
        let area = ui.max_rect();
        let mark = Rect::from_center_size(pos2(area.left() + 18.0, area.center().y), vec2(36.0, 36.0));
        logo.paint(ui, mark, Color32::WHITE);
        let mut x = mark.right() + 14.0;
        if area.width() > 720.0 {
            let has_room = area.width() > 1060.0;
            let up = if has_room { 8.0 } else { 0.0 };
            let name = ui.painter().text(pos2(x, area.center().y - up), Align2::LEFT_CENTER, "RENEGADE", theme::title(22.0), TEXT);
            x = name.right() + 44.0;
            if has_room {
                let small = ui.painter().text(pos2(name.left(), area.center().y + 14.0), Align2::LEFT_CENTER, COPYRIGHT, theme::text(10.5), DIM);
                x = small.right() + 28.0;
            }
        } else {
            x += 10.0;
        }
        for (page, name) in PAGES {
            let galley = ui.painter().layout_no_wrap(name.into(), theme::text(18.0), TEXT);
            let size = vec2(galley.size().x + 44.0, 52.0);
            let rect = Rect::from_min_size(pos2(x, area.center().y - size.y / 2.0), size);
            let tab = ui.interact(rect, ui.id().with(("tab", name)), Sense::CLICK);
            if tab.clicked() {
                self.go_to(page);
            }
            // The color goes over to the page that was chosen.
            let here = ease_out(ui.ctx().animate_bool_with_time(tab.id.with("here"), self.page == page, 0.3));
            let look = theme::Look {
                fill: theme::mix(theme::PLAIN.fill, theme::STRONG.fill, here),
                over: theme::mix(theme::PLAIN.over, theme::STRONG.over, here),
                ..theme::PLAIN
            };
            let face = theme::paint_button(ui, &tab, look);
            ui.painter().galley(face.center() - galley.size() / 2.0, galley, TEXT);
            tab.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, self.page == page, name));
            x = rect.right() + 12.0;
        }
        // On the right: the gamepad, the project's page, who plays, and full screen.
        let full = Rect::from_center_size(pos2(area.right() - 26.0, area.center().y), vec2(52.0, 52.0));
        let button = ui.interact(full, ui.id().with("full"), Sense::CLICK).on_hover_text("Full screen (F11)");
        let over = ease_out(ui.ctx().animate_bool_with_time(button.id, button.hovered(), 0.2));
        let color = theme::mix(DIM, TEXT, over);
        let face = theme::paint_button(ui, &button, theme::PLAIN);
        let (c, r, l) = (face.center(), 8.0 + over * 2.5, 5.0);
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let corner = c + vec2(sx * r, sy * r);
            let line = vec![corner - vec2(0.0, sy * l), corner, corner - vec2(sx * l, 0.0)];
            ui.painter().add(egui::Shape::line(line, Stroke::new(2.0, color)));
        }
        if button.clicked() {
            actions.push(Action::Fullscreen);
        }
        let user = full.translate(vec2(-64.0, 0.0));
        let accounts = &saved.settings.accounts;
        if let Some(account) = accounts.all().get(accounts.index()) {
            let button = ui.interact(user, ui.id().with("user"), Sense::CLICK).on_hover_text(account.shown_name());
            let face = theme::paint_button(ui, &button, theme::PLAIN);
            self.pictures.paint(ui, account, Rect::from_center_size(face.center(), vec2(36.0, 36.0)));
            if button.clicked() {
                self.go_to(Page::Settings);
            }
        }
        let page = user.translate(vec2(-64.0, 0.0));
        let button = ui.interact(page, ui.id().with("github"), Sense::CLICK).on_hover_text("Renegade on GitHub");
        let over = ease_out(ui.ctx().animate_bool_with_time(button.id, button.hovered(), 0.2));
        let face = theme::paint_button(ui, &button, theme::PLAIN);
        let side = 24.0 + over * 4.0;
        self.github.paint(ui, Rect::from_center_size(face.center(), vec2(side, side)), theme::mix(DIM, TEXT, over));
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Renegade on GitHub"));
        if button.clicked() {
            actions.push(Action::ShowPage);
        }
        if let Some(name) = held.pad.name.as_ref().filter(|_| area.width() > 900.0 && self.page != Page::Library) {
            let at = pos2(page.left() - 16.0, area.center().y);
            let text = ui.painter().text(at, Align2::RIGHT_CENTER, name, theme::text(14.0), DIM);
            ui.painter().circle_filled(pos2(text.left() - 12.0, area.center().y), 3.5, Color32::from_rgb(110, 230, 140));
        }
    }

    fn library(&mut self, ui: &mut Ui, saved: &mut Saved, held: &Held, actions: &mut Vec<Action>) {
        if self.entries.is_empty() {
            return self.nothing(ui, actions);
        }
        if self.home.shows_all {
            return self.shelf(ui, actions);
        }
        self.home(ui, saved, held, actions);
    }

    fn nothing(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let center = ui.max_rect().center();
        let (head, note) = if self.is_scanning {
            ("Looking for games", "This only takes a moment.")
        } else {
            ("Your library is empty", "Choose the folder with your homebrew and decrypted games.")
        };
        ui.painter().text(center - vec2(0.0, 74.0), Align2::CENTER_CENTER, head, theme::title(38.0), TEXT);
        ui.painter().text(center - vec2(0.0, 30.0), Align2::CENTER_CENTER, note, theme::text(16.5), DIM);
        if !self.is_scanning {
            let button = Rect::from_center_size(center + vec2(0.0, 44.0), vec2(290.0, 72.0));
            if theme::main_button(ui, button, "Choose a folder", true).clicked() {
                actions.push(Action::ChooseFolder);
            }
        }
    }

    fn shelf(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        const WIDTH: f32 = 150.0;
        const GAP: f32 = 18.0;
        const NAME: f32 = 34.0;
        let list = self.found();
        ui.horizontal(|ui| {
            ui.label(RichText::new("All games").font(theme::title(20.0)));
            ui.label(RichText::new(list.len().to_string()).color(DIM).size(15.0));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if theme::button(ui, "Back", theme::PLAIN).clicked() {
                    self.home.shows_all = false;
                }
                let field = egui::TextEdit::singleline(&mut self.search).hint_text("Search").desired_width(190.0);
                ui.add(field.margin(vec2(14.0, 13.0)));
                if theme::button(ui, "Add a folder", theme::PLAIN).clicked() {
                    actions.push(Action::ChooseFolder);
                }
            });
        });
        ui.add_space(6.0);
        if list.is_empty() {
            ui.label(RichText::new(format!("Nothing is called \"{}\"", self.search.trim())).color(DIM));
            return;
        }
        let width = ui.available_width() - 14.0;
        let columns = ((width + GAP) / (WIDTH + GAP)).floor().max(1.0);
        let tile = (width - GAP * (columns - 1.0)) / columns;
        self.columns = columns as usize;
        let row = tile + NAME;
        let rows = list.len().div_ceil(self.columns);
        let chosen = list.iter().position(|&i| Some(&self.entries[i].program.path) == self.chosen.as_ref());
        ui.spacing_mut().item_spacing.y = GAP - 6.0;
        let step = row + GAP - 6.0;
        let mut scroll = egui::ScrollArea::vertical().auto_shrink(false);
        if let Some(place) = chosen.filter(|_| std::mem::take(&mut self.follow)) {
            // The middle of its row in the middle of what is visible.
            let y = (place / self.columns) as f32 * step + row / 2.0 - ui.available_height() / 2.0;
            scroll = scroll.vertical_scroll_offset(y.max(0.0));
        }
        // Only the rows that can be seen cost anything, however many there are.
        scroll.show_rows(ui, row, rows, |ui, visible| {
            for y in visible {
                let (area, _) = ui.allocate_exact_size(vec2(width, row), Sense::hover());
                for (x, &index) in list.iter().skip(y * self.columns).take(self.columns).enumerate() {
                    let at = area.min + vec2(x as f32 * (tile + GAP), 0.0);
                    let rect = Rect::from_min_size(at, vec2(tile, row));
                    self.tile(ui, rect, index, actions);
                }
            }
        });
    }

    fn tile(&mut self, ui: &mut Ui, rect: Rect, index: usize, actions: &mut Vec<Action>) {
        let entry = &self.entries[index];
        let response = ui.interact(rect, ui.id().with(&entry.program.path), Sense::CLICK);
        let is_chosen = self.chosen.as_ref() == Some(&entry.program.path);
        let place = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width())).shrink(5.0);
        // It stays where it is, and only comes a little closer.
        let over = ease_out(ui.ctx().animate_bool_with_time(response.id.with("over"), response.hovered(), 0.2));
        let down = ui.ctx().animate_bool_with_time(response.id.with("down"), response.is_pointer_button_down_on(), 0.08);
        let picture = place.expand(over * 3.5 - down * 4.0);
        if over > 0.0 {
            let [r, g, b] = entry.color.map(|v| (v * 255.0) as u8);
            let color = Color32::from_rgb(r, g, b).gamma_multiply(0.5 * over);
            ui.painter().add(egui::Shadow { offset: [0, 8], blur: 30, spread: 0, color }.as_shape(picture, 14));
        }
        show_cover(ui, picture, entry, 14);
        if entry.program.problem.is_some() {
            ui.painter().rect_filled(picture, 14, Color32::from_black_alpha(150));
            ui.painter().text(picture.center(), Align2::CENTER_CENTER, "Encrypted", theme::text(14.0), TEXT);
        }
        let chosen = ui.ctx().animate_bool_with_time(response.id.with("chosen"), is_chosen, 0.18);
        let ring = theme::mix(TEXT.gamma_multiply(0.55 * over), RED, chosen);
        // It closes in on the one that was chosen.
        let gap = if is_chosen { 3.0 + 7.0 * (1.0 - ease_out(chosen)) } else { 3.0 };
        ui.painter().rect_stroke(picture.expand(gap), 17, Stroke::new(2.0, ring), StrokeKind::Outside);
        let color = if is_chosen || response.hovered() { TEXT } else { DIM };
        let mut job = egui::text::LayoutJob::simple_singleline(entry.program.name.clone(), theme::text(14.5), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(place.width());
        let name = ui.painter().layout_job(job);
        ui.painter().galley(pos2(place.left(), place.bottom() + 9.0), name, color);
        if response.clicked() {
            self.choose(index, actions);
        }
        if response.double_clicked() {
            actions.push(Action::Wave(picture.center(), 0.9));
            self.play(actions);
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, is_chosen, &self.entries[index].program.name)
        });
    }
}

fn show_cover(ui: &Ui, rect: Rect, entry: &Entry, radius: u8) {
    if let Some(cover) = &entry.cover {
        let image = egui::Image::new((cover.id(), rect.size())).corner_radius(CornerRadius::same(radius));
        return image.paint_at(ui, rect);
    }
    // Programs without a picture get one from their name.
    let [r, g, b] = entry.color.map(|v| (v * 255.0) as u8);
    let color = Color32::from_rgb(r, g, b);
    ui.painter().rect_filled(rect, radius, theme::mix(PANEL, color, 0.55));
    let mut letters = entry.program.name.split_whitespace().filter_map(|w| w.chars().next());
    let short: String = [letters.next(), letters.next()].into_iter().flatten().flat_map(char::to_uppercase).collect();
    let font = theme::title(rect.width() * 0.42);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, short, font, Color32::from_white_alpha(225));
}

fn details(program: &Program, played: Option<&Played>) -> String {
    let mut parts = Vec::new();
    if !program.author.is_empty() {
        parts.push(format!("by {}", program.author));
    }
    parts.push(program.kind.to_string());
    if !program.version.is_empty() {
        parts.push(format!("version {}", program.version));
    }
    if program.size != 0 {
        parts.push(format!("{:.1} MB", program.size as f64 / (1 << 20) as f64));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let line = parts.join("   ");
    match played {
        Some(p) => format!("{line}\nPlayed for {}, last {}", length(p.seconds), ago(now.saturating_sub(p.last))),
        None => format!("{line}\nNot played yet"),
    }
}

fn length(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => "less than a minute".into(),
        (0, 1) => "1 minute".into(),
        (0, minutes) => format!("{minutes} minutes"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

fn ago(seconds: u64) -> String {
    match seconds / 86400 {
        0 if seconds < 3600 => "just now".into(),
        0 => format!("{} h ago", seconds / 3600),
        1 => "yesterday".into(),
        days => format!("{days} days ago"),
    }
}

/// A color that is always the same for a name.
fn color_of(name: &str) -> [f32; 3] {
    let hash = name.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    egui::ecolor::Hsva::new((hash % 360) as f32 / 360.0, 0.72, 0.85, 1.0).to_rgb()
}

/// The color that stands out most in a picture, bright enough for light.
fn main_color(cover: &Cover) -> [f32; 3] {
    const HUES: usize = 24;
    let mut sums = [[0.0f32; 4]; HUES];
    for pixel in cover.rgba.chunks_exact(4).step_by(7) {
        let color = egui::ecolor::Hsva::from_srgb([pixel[0], pixel[1], pixel[2]]);
        let weight = color.s * color.s * color.v;
        let sum = &mut sums[(color.h * HUES as f32) as usize % HUES];
        for (sum, value) in sum.iter_mut().zip(&pixel[..3]) {
            *sum += *value as f32 * weight;
        }
        sum[3] += weight;
    }
    let best = sums.iter().max_by(|a, b| a[3].total_cmp(&b[3])).expect("there are hues");
    // Pictures without color leave the light as it is.
    if best[3] < 1.0 {
        return scene::RED;
    }
    let [r, g, b] = [0, 1, 2].map(|i| best[i] / best[3]);
    let scale = 0.9 / (r.max(g).max(b) / 255.0).max(0.01) / 255.0;
    [r * scale, g * scale, b * scale]
}

/// Both halves of the logo strike together, and it goes past the viewer.
fn show_boot(ui: &Ui, logo: &Logo, time: f32) {
    let screen = ui.ctx().screen_rect();
    let away = ease_in((time - HOLD) / (BOOT - HOLD));
    let side = (screen.height() * 0.34).min(300.0);
    let come = 1.0 - ease_in(time / MEET);
    let far = screen.width() * 0.62 * come;
    // The strike shakes it for a moment.
    let after = (time - MEET).max(0.0);
    let shake = if time > MEET { (after * 70.0).sin() * 9.0 * (-after * 11.0).exp() } else { 0.0 };
    let press = if time > MEET { 1.0 - 0.10 * (-after * 13.0).exp() } else { 1.0 };
    let rect = Rect::from_center_size(screen.center() + vec2(shake, 0.0), vec2(side, side) * press * (1.0 + away * 1.6));
    let moved = [(pos2(-far, -far * 0.32), -come * 0.9), (pos2(far, far * 0.32), come * 0.9)];
    logo.paint_apart(ui, rect, moved, Color32::WHITE.gamma_multiply(1.0 - away));
    if time > MEET {
        // Sparks fly from where they met.
        let glow = (-after * 6.0).exp();
        for i in 0..26 {
            let turn = i as f32 * 2.399;
            let speed = 0.55 + (i * 37 % 17) as f32 / 17.0;
            let way = vec2(turn.cos(), turn.sin()) * side * speed * (1.0 - (-after * 4.5).exp());
            let start = screen.center() + way * 0.88 + vec2(0.0, after * after * 160.0);
            let color = Color32::from_rgb(255, 170, 120).gamma_multiply(glow);
            ui.painter().line_segment([start, start + way.normalized() * 16.0 * glow], Stroke::new(2.4, color));
        }
    }
}

fn show_loading(ui: &Ui, logo: &Logo, name: &str, time: f32, shaders: (usize, usize)) {
    let screen = ui.max_rect();
    let shown = ease_out(time / 0.35);
    let side = 96.0;
    let rect = Rect::from_center_size(screen.center() - vec2(0.0, 52.0), vec2(side, side));
    // The halves breathe apart and together again.
    let gap = (1.0 - (time * 3.2).cos()) * 3.5;
    let color = Color32::WHITE.gamma_multiply(shown);
    logo.paint_apart(ui, rect, [(pos2(-gap, 0.0), 0.0), (pos2(gap, 0.0), 0.0)], color);
    let at = screen.center() + vec2(0.0, 36.0);
    ui.painter().text(at, Align2::CENTER_CENTER, name, theme::title(30.0), TEXT.gamma_multiply(shown));
    ui.ctx().request_repaint();
    if shaders.0 < shaders.1 {
        return super::progress::show(ui, at + vec2(0.0, 40.0), shaders, shown);
    }
    let track = Rect::from_center_size(at + vec2(0.0, 40.0), vec2(220.0, 3.0));
    ui.painter().rect_filled(track, 1.5, LINE.gamma_multiply(shown));
    let x = ((time * 1.1).fract() * 1.4 - 0.2) * track.width();
    let part = Rect::from_min_size(track.min + vec2(x - 35.0, 0.0), vec2(70.0, 3.0)).intersect(track);
    ui.painter().rect_filled(part, 1.5, RED.gamma_multiply(shown));
}

pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, now: &mut T, all: &[(T, &str)]) -> bool {
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = 8.0;
    // The layout goes from right to left.
    for (value, name) in all.iter().rev() {
        let is_chosen = now == value;
        let look = if is_chosen { theme::CHOSEN } else { theme::PLAIN };
        if theme::button(ui, name, look).clicked() && !is_chosen {
            (*now, changed) = (*value, true);
        }
    }
    changed
}

fn show_settings(
    ui: &mut Ui,
    logo: &Logo,
    pictures: &mut Pictures,
    settings: &mut Settings,
    actions: &mut Vec<Action>,
) {
    const WIDEST: f32 = 860.0;
    let mut changed = false;
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(WIDEST));
        changed |= accounts::show(ui, pictures, &mut settings.accounts, actions);
        theme::heading(ui, "Game folders");
        let mut gone = None;
        for (i, folder) in settings.folders.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.set_min_height(54.0);
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if theme::button(ui, "Remove", theme::PLAIN).on_hover_text("The files stay where they are").clicked() {
                        gone = Some(i);
                    }
                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(folder.display().to_string()).truncate());
                    });
                });
            });
        }
        if let Some(i) = gone {
            settings.folders.remove(i);
            (changed, _) = (true, actions.push(Action::Scan));
        }
        ui.horizontal(|ui| {
            if theme::button(ui, "Add a folder", theme::PLAIN).clicked() {
                actions.push(Action::ChooseFolder);
            }
            if theme::button(ui, "Look for games again", theme::PLAIN).clicked() {
                actions.push(Action::Scan);
            }
        });
        theme::heading(ui, "Graphics");
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            changed |= crate::ui::graphics::show(ui, settings);
        });
        theme::heading(ui, "Playing");
        changed |= while_playing(ui, settings);
        changed |= theme::setting(ui, "Full screen", "Games start without a window frame.", |ui| {
            theme::switch(ui, &mut settings.fullscreen, "Full screen").changed()
        });
        changed |= theme::setting(ui, "Network", "Local lets games reach others, but only this computer can reach them.", |ui| {
            choice(ui, &mut settings.network, &[(Network::Off, "Off"), (Network::Local, "Local"), (Network::Open, "Open")])
        });
        theme::heading(ui, "Console");
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            changed |= crate::ui::console::show(ui, settings);
        });
        theme::heading(ui, "Renegade");
        changed |= theme::setting(ui, "Animations", "The start animation and the moving light.", |ui| {
            theme::switch(ui, &mut settings.animations, "Animations").changed()
        });
        changed |= theme::setting(ui, "Terminal", "How much Renegade tells there. All makes games slower.", |ui| {
            let all = [(Detail::Quiet, "Problems"), (Detail::Normal, "Normal"), (Detail::All, "All")];
            choice(ui, &mut settings.log, &all)
        });
        theme::setting(ui, "Your data", &format!("Saves, settings and pictures are in {}", data::folder().display()), |ui| {
            if theme::button(ui, "Open the folder", theme::PLAIN).clicked() {
                actions.push(Action::ShowFolder(data::folder()));
            }
        });
        theme::heading(ui, "Debug");
        changed |= crate::ui::debug::show(ui, settings);
        theme::heading(ui, "About");
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
            logo.paint(ui, rect, Color32::WHITE);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(RichText::new(format!("Renegade {}", env!("CARGO_PKG_VERSION"))).size(17.0));
                let lines = [
                    "© 2026 TS-DEV-DEBUG-V2. Free software under the AGPL-v3.0.",
                    "The runtime of SwitchRECOMP-Tool by Dekopon-dev was studied for this project.",
                    "Renegade does not enable piracy. Only play games that you dumped from your own console.",
                    "Not affiliated with Nintendo.",
                ];
                for line in lines {
                    ui.label(RichText::new(line).size(14.0).color(DIM));
                }
            });
        });
        ui.add_space(30.0);
    });
    if changed {
        actions.push(Action::Save);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_has_the_color_of_the_cover() {
        let mut rgba = [20, 20, 20, 255].repeat(700);
        rgba.extend([30, 60, 200, 255].repeat(300));
        let [r, g, b] = main_color(&Cover { width: 100, height: 10, rgba });
        assert!(b > 0.85 && r < 0.2 && g < 0.35, "{r} {g} {b}");
        let gray = Cover { width: 10, height: 10, rgba: [128; 400].to_vec() };
        assert_eq!(main_color(&gray), scene::RED);
    }

    #[test]
    fn times_read_well() {
        let lengths = [5, 60, 150, 7500].map(length);
        assert_eq!(lengths, ["less than a minute", "1 minute", "2 minutes", "2 h 5 min"]);
        assert_eq!([10, 7300, 90000, 300000].map(ago), ["just now", "2 h ago", "yesterday", "3 days ago"]);
    }
}
