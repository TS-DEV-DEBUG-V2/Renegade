// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell/options.rs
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

//! What can be done with one game: starting it, its mods, and its folders.

use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Color32, Key, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder};

use renegadeloader::mods::{self, Mod};

use super::saves::Saves;
use super::storage::Storage;
use super::{details, extras, favorites, own, report, show_cover, Action, Shell};
use crate::settings::Saved;
use crate::ui::rows;
use crate::ui::theme::{self, ease_out, DIM, LINE, PANEL, TEXT};
use crate::{cheats, data, library};

pub struct Options {
    path: PathBuf,
    /// The number of the program, which homebrew does not have.
    id: Option<u64>,
    mods: Vec<Mod>,
    cheats: Vec<cheats::Listed>,
    saves: Option<Saves>,
    extras: Option<extras::Page>,
    storage: Storage,
}

impl Shell {
    pub fn has_options(&self) -> bool {
        self.options.is_some()
    }

    /// Opens it for the game that is chosen.
    pub fn open_options(&mut self) {
        let Some(path) = self.chosen.clone() else { return };
        let id = library::id_of(&path);
        let folder = id.map(data::mods);
        let mods = folder.as_ref().map(|f| mods::find(f)).unwrap_or_default();
        let cheats = folder.map(|f| cheats::list(&f)).unwrap_or_default();
        let extras = id.map(|id| extras::Page::of(id, &path));
        let storage = Storage::of(&path);
        self.options = Some(Options { path, id, mods, cheats, saves: id.map(Saves::of), extras, storage });
        self.is_new = true;
    }

    /// Saves, mods or updates were brought, so there are others now.
    pub fn look_again(&mut self) {
        if let Some(options) = &mut self.options {
            options.saves = options.id.map(Saves::of);
            options.extras = options.id.map(|id| extras::Page::of(id, &options.path));
            options.mods = options.id.map(|id| mods::find(&data::mods(id))).unwrap_or_default();
        }
    }

    /// On top of the page, at its right.
    pub(super) fn options(&mut self, ui: &mut Ui, saved: &mut Saved, actions: &mut Vec<Action>) {
        const WIDTH: f32 = 520.0;
        let Some(options) = &mut self.options else { return };
        let Some(entry) = self.entries.iter().find(|e| e.program.path == options.path) else {
            self.options = None;
            return;
        };
        if std::mem::take(&mut self.is_new) {
            rows::focus_first(ui.ctx());
        }
        let screen = ui.ctx().screen_rect();
        let shown = ease_out(ui.ctx().animate_bool_with_time(ui.id().with(("options", &options.path)), true, 0.25));
        ui.painter().rect_filled(screen, 0, Color32::from_black_alpha((150.0 * shown) as u8));
        let outside = ui.interact(screen, ui.id().with("outside"), Sense::CLICK);
        let width = WIDTH.min(screen.width());
        let panel = Rect::from_min_size(pos2(screen.right() - width * shown, screen.top()), vec2(width, screen.height()));
        ui.interact(panel, ui.id().with("panel"), Sense::CLICK);
        ui.painter().rect_filled(panel, 0, PANEL);
        ui.painter().rect_stroke(panel, 0, Stroke::new(1.0, LINE), StrokeKind::Outside);
        let inside = panel.shrink2(vec2(30.0, 28.0));
        let picture = Rect::from_min_size(inside.min, vec2(92.0, 92.0));
        show_cover(ui, picture, entry, 8);
        let room = inside.right() - picture.right() - 18.0;
        let mut job = egui::text::LayoutJob::simple(entry.program.name.clone(), theme::title(23.0), TEXT, room);
        job.wrap.max_rows = 1;
        let name = ui.painter().layout_job(job);
        ui.painter().galley(pos2(picture.right() + 18.0, picture.top() + 2.0), name, TEXT);
        let note = details(&entry.program, saved.played.get(&options.path));
        let note = ui.painter().layout(note, theme::text(13.5), DIM, room);
        ui.painter().galley(pos2(picture.right() + 18.0, picture.top() + 36.0), note, DIM);

        let (mut plays, mut is_moved, mut closes) = (false, false, outside.clicked() || ui.input(|i| i.key_pressed(Key::Escape)));
        let below = Rect::from_min_max(pos2(inside.left(), picture.bottom() + 12.0), inside.max);
        ui.scope_builder(UiBuilder::new().max_rect(below), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(panel));
            let can_run = entry.program.problem.is_none();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                // Room for what goes around a button.
                ui.add_space(12.0);
                let play = theme::button(ui, if can_run { "Start" } else { "Close" }, theme::STRONG);
                rows::take_focus(ui, &play);
                if play.clicked() {
                    (plays, closes) = (can_run, true);
                }
                if favorites::show(ui, &options.path, saved) {
                    is_moved = true;
                    actions.push(Action::Save);
                }
                if let Some(saves) = &mut options.saves {
                    saves.show(ui, actions);
                }
                if own::show(ui, &options.path, saved) {
                    actions.push(Action::Save);
                }
                options.storage.show(ui);
                theme::heading(ui, "Compatibility");
                let note = "Opens a form on GitHub. You can change it before you send it.";
                if rows::action(ui, "Tell others how it runs", note, "Open") {
                    actions.push(Action::ShowAddress(report::page(&entry.program)));
                }
                let Some(id) = options.id else {
                    theme::keep_focus_visible(ui);
                    return;
                };
                if let Some(extras) = &mut options.extras {
                    extras.show(ui, actions);
                }
                theme::heading(ui, "Mods");
                if options.mods.is_empty() {
                    let text = "Mods for consoles work here as well. They have a folder named romfs or exefs inside.";
                    ui.label(RichText::new(text).color(DIM));
                }
                let mut changed = None;
                for one in &mut options.mods {
                    let note = match (one.has_data, one.has_programs) {
                        (true, true) => "Files and changes of the program",
                        (true, false) => "Files",
                        _ => "Changes of the program",
                    };
                    if rows::switch(ui, &one.name, note, &mut one.is_on) {
                        changed = Some((one.name.clone(), one.is_on));
                    }
                }
                if let Some((name, is_on)) = changed {
                    if let Err(error) = mods::set(&data::mods(id), &name, is_on) {
                        renegadelog::error!(Files, "The mod \"{name}\" cannot be turned on or off: {error}");
                    }
                }
                if rows::action(ui, "Add a ZIP file", "It is unpacked into the folder with your mods.", "Choose a file") {
                    actions.push(Action::ChooseMod(id, false));
                }
                if rows::action(ui, "Add a folder", "It is copied there, and the old one stays.", "Choose a folder") {
                    actions.push(Action::ChooseMod(id, true));
                }
                if !options.cheats.is_empty() {
                    theme::heading(ui, "Cheats");
                }
                let mut changed = None;
                for one in &mut options.cheats {
                    if rows::switch(ui, &one.name, "From the next start of the game on", &mut one.is_on) {
                        changed = Some((one.name.clone(), one.is_on));
                    }
                }
                if let Some((name, is_on)) = changed {
                    if let Err(error) = cheats::set(&data::mods(id), &name, is_on) {
                        renegadelog::error!(Files, "The cheat \"{name}\" cannot be turned on or off: {error}");
                    }
                }
                ui.add_space(6.0);
                if theme::button(ui, "Open the mods folder", theme::PLAIN).clicked() {
                    actions.push(Action::ShowFolder(data::mods(id)));
                }
                let saves = data::saves().join(format!("{id:016x}"));
                if saves.is_dir() && theme::button(ui, "Open the saves folder", theme::PLAIN).clicked() {
                    actions.push(Action::ShowFolder(saves));
                }
                ui.add_space(8.0);
                ui.label(RichText::new(format!("Program {id:016x}")).color(DIM).size(12.5));
                theme::keep_focus_visible(ui);
            });
        });
        let key = pos2(panel.right() - 30.0, panel.bottom() - 20.0);
        ui.painter().text(key, Align2::RIGHT_CENTER, "B or Esc: back", theme::text(13.5), DIM);
        if closes {
            self.options = None;
        }
        if is_moved {
            self.sort(saved);
        }
        if plays {
            self.play(actions);
        }
    }
}

#[test]
fn a_gamepad_starts_at_the_first_button() {
    use crate::ui::controls::Held;
    let context = theme::context();
    let (logo, mut saved, mut shell) = (crate::ui::logo::Logo::new(&context), Saved::default(), Shell::new(false));
    let program = |name: &str| library::Program {
        path: name.into(),
        name: name.into(),
        author: String::new(),
        version: String::new(),
        kind: "Homebrew",
        size: 0,
        cover: None,
        problem: None,
    };
    shell.set_programs(&context, vec![program("a"), program("b")], &saved);
    let mut time = 0.0;
    let mut press = |key: Option<Key>| {
        let mut actions = Vec::new();
        for pressed in [true, false] {
            let events = key.map(|key| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() });
            time += 0.1;
            let screen_rect = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0)));
            let input = egui::RawInput { screen_rect, time: Some(time), events: events.into_iter().collect(), ..Default::default() };
            let held = Held { keys: &[], pad: &Default::default(), motion: Default::default(), leaving: 0.0 };
            let _ = context.run(input, |c| actions.extend(shell.show(c, &logo, &mut saved, &held)));
        }
        (actions, shell.has_options(), context.memory(|m| m.focused().is_some()))
    };
    press(None);
    press(Some(Key::ArrowRight));
    let (_, is_open, has_focus) = press(Some(Key::F10));
    assert!(is_open && has_focus, "{is_open} {has_focus}");
    assert_eq!(press(None).2, true);
    let (actions, is_open, _) = press(Some(Key::Enter));
    assert!(!is_open && actions.contains(&Action::Play("b".into())), "{actions:?}");
}
