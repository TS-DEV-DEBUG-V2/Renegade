// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/app/dialogs.rs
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


//! Screens of the system that a running game opens, and what it tells in a corner: how they come from the console to the
//! window, and what was chosen back to the console.

use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{ColorImage, Key};
use gilrs::Button;
use renegadekernel::{Choice, Ending, PageWish, Process, Screen as Asked};
use winit::keyboard::KeyCode;

use super::{save_picture, App, Event, Game, Link};
use crate::input::Control;
use crate::settings::Network;
use crate::ui::dialog::Dialog;
use crate::ui::menu::Wish;
use crate::ui::notices::Notice;
use crate::web::{Told, WebPage};

/// Width and height of the pictures that programs keep, and of those that the corner shows.
const PICTURE: (u32, u32) = (1280, 720);
const SMALL: u32 = 128;
/// Names that web pages have for buttons.
const NAMES: [(Control, &str); 10] = [
    (Control::A, "A"),
    (Control::B, "B"),
    (Control::X, "X"),
    (Control::Y, "Y"),
    (Control::L, "L"),
    (Control::R, "R"),
    (Control::ZL, "ZL"),
    (Control::ZR, "ZR"),
    (Control::Plus, "+"),
    (Control::Minus, "-"),
];

/// What the console and the window exchange about screens.
#[derive(Default)]
pub(super) struct Screens {
    asked: Mutex<Option<Asked>>,
    choice: Mutex<Option<Choice>>,
    notices: Mutex<Vec<renegadekernel::Notice>>,
}

/// What the window has of them for one game.
#[derive(Default)]
pub(super) struct Open {
    pub dialog: Option<Dialog>,
    page: Option<WebPage>,
    /// A page that is opened once the window is white.
    wanted: Option<PageWish>,
}

impl Open {
    pub fn is_there(&self) -> bool {
        self.dialog.is_some() || self.has_page()
    }

    /// Whether a page is open, or will be at once.
    pub fn has_page(&self) -> bool {
        self.page.is_some() || self.wanted.is_some()
    }
}

/// The console's side, which looks here all the time. `seen` is the number of the screen that it told of last.
pub(super) fn exchange(link: &Link, p: &mut Process, seen: &mut Option<u32>, tell: impl Fn(fn(u32) -> Event)) {
    p.show_screens(true);
    if let Some(choice) = link.screens.choice.lock().unwrap().take() {
        p.answer_screen(choice);
    }
    let number = p.screen().map(|s| s.0);
    if number != *seen {
        *seen = number;
        *link.screens.asked.lock().unwrap() = p.screen().map(|s| s.1.clone());
        tell(Event::Screen);
    }
    while let Some(notice) = p.take_notice() {
        link.screens.notices.lock().unwrap().push(notice);
        tell(Event::Notice);
    }
}

/// A picture as the corner shows it.
fn small(picture: image::DynamicImage) -> ColorImage {
    let picture = picture.thumbnail(SMALL, SMALL).to_rgba8();
    ColorImage::from_rgba_unmultiplied([picture.width() as usize, picture.height() as usize], &picture)
}

impl App {
    fn open_game(&mut self, number: u32) -> Option<&mut Game> {
        self.game.as_mut().filter(|g| g.number == number)
    }

    /// Whether a screen of the system is open and nothing is over it.
    pub(super) fn has_dialog(&self) -> bool {
        self.game.as_ref().is_some_and(|g| !g.has_menu && g.open.is_there())
    }

    /// The program opened a screen, or wants none any more.
    pub(super) fn open_screen(&mut self, number: u32) {
        let Some(game) = self.game.as_mut().filter(|g| g.number == number) else { return };
        let asked = game.link.screens.asked.lock().unwrap().take();
        game.open = Open::default();
        let Some(screen) = &mut self.screen else { return };
        match asked {
            Some(Asked::Page(wish)) => {
                game.open.wanted = Some(wish);
            }
            Some(other) => game.open.dialog = Dialog::new(other),
            None => {}
        }
        screen.window.request_redraw();
        self.forget_input();
    }

    /// Opens the page that waits for a white window. The browser takes a moment to start, and nothing is drawn meanwhile.
    pub(super) fn open_page(&mut self) {
        let proxy = self.proxy.clone();
        let has_network = self.saved.settings.network == Network::Open;
        let (Some(game), Some(screen)) = (&mut self.game, &mut self.screen) else { return };
        let Some(wish) = game.open.wanted.take() else { return };
        let number = game.number;
        let tell = move |told| drop(proxy.send_event(Event::Web(number, told)));
        match WebPage::open(&screen.window, &wish, has_network, tell) {
            Ok(page) => game.open.page = Some(page),
            Err(error) => {
                renegadelog::warn!(App, "A web page cannot be shown: {error}");
                screen.message.tell(format!("The game wanted to show a web page. {error}."));
                *game.link.screens.choice.lock().unwrap() = Some(Choice::Closed);
            }
        }
        screen.window.request_redraw();
    }

    /// Brings the page up to date with the corners of the window.
    pub(super) fn tell_page(&mut self, shown: Option<f32>) {
        let settings = &self.saved.settings;
        let Some(game) = self.game.as_mut().filter(|g| !g.has_menu) else { return };
        let Some(page) = &mut game.open.page else { return };
        let left = if settings.shows_shaders { crate::ui::shaders::text() } else { String::new() };
        let speed = *game.link.speed.lock().unwrap();
        let right = if settings.shows_speed { crate::ui::menu::speed_text(speed, shown) } else { String::new() };
        page.tell(left, right);
        if let Some(screen) = &mut self.screen {
            let next = Instant::now() + Duration::from_millis(250);
            screen.due = Some(screen.due.map_or(next, |due| due.min(next)));
        }
    }

    /// Nothing that was held before is held for what comes now.
    fn forget_input(&mut self) {
        self.keys.clear();
        self.touches.clear();
        self.update_controller();
    }

    fn choose(&mut self, choice: Choice) {
        if let Some(game) = &mut self.game {
            (game.open, game.is_hushed) = (Open::default(), true);
            *game.link.screens.choice.lock().unwrap() = Some(choice);
        }
        self.forget_input();
        self.redraw();
    }

    /// Hands over what was chosen, if something was.
    pub(super) fn finish_dialog(&mut self) {
        let dialog = self.game.as_mut().and_then(|g| g.open.dialog.as_mut());
        if let Some(choice) = dialog.and_then(Dialog::take_choice) {
            self.choose(choice);
        }
    }

    /// Something that a web page says.
    pub(super) fn heard(&mut self, number: u32, told: Told) {
        if self.open_game(number).is_none_or(|g| g.open.page.is_none()) {
            return;
        }
        match told {
            Told::Ended(ending) => self.choose(Choice::Page(ending)),
            Told::Ready => {
                let Some(game) = &mut self.game else { return };
                let has_menu = game.has_menu;
                if let Some(page) = &mut game.open.page {
                    page.ready();
                    page.show(!has_menu);
                }
                self.redraw();
            }
            Told::Unfocused => {
                if let Some(page) = self.game.as_ref().and_then(|g| g.open.page.as_ref()) {
                    page.take_keys();
                }
            }
            Told::Fullscreen => self.wish(Wish::Fullscreen),
            Told::Key(name) => self.page_key(&name),
        }
    }

    /// A key on a web page, which does what it does in the game.
    fn page_key(&self, name: &str) {
        // Browsers and the window have the same names for keys.
        let keys = &self.saved.settings.bindings.keys;
        let control = keys.iter().find(|(_, key)| format!("{key:?}") == name).map(|k| *k.0);
        let arrow = name.strip_prefix("Arrow");
        let button = match control {
            Some(Control::Up | Control::LeftUp) => Some("Up"),
            Some(Control::Down | Control::LeftDown) => Some("Down"),
            Some(Control::Left | Control::LeftLeft) => Some("Left"),
            Some(Control::Right | Control::LeftRight) => Some("Right"),
            Some(control) => NAMES.iter().find(|n| n.0 == control).map(|n| n.1),
            None if name == "Enter" || name == "Space" => Some("A"),
            None if name == "Backspace" => Some("B"),
            None => arrow,
        };
        let page = self.game.as_ref().and_then(|g| g.open.page.as_ref());
        if let (Some(page), Some(button)) = (page, button) {
            page.press(button);
        }
    }

    /// The menu lies over pages, which are no part of the picture.
    pub(super) fn show_page(&self, is_shown: bool) {
        if let Some(page) = self.game.as_ref().and_then(|g| g.open.page.as_ref()) {
            page.show(is_shown);
        }
    }

    pub(super) fn fit_page(&self) {
        let page = self.game.as_ref().and_then(|g| g.open.page.as_ref());
        if let (Some(page), Some(screen)) = (page, &self.screen) {
            page.fit(&screen.window);
        }
    }

    /// A key while a screen is open. Returns whether that was all.
    pub(super) fn dialog_key(&mut self, key: KeyCode, is_down: bool) -> bool {
        if is_down {
            let open = self.game.as_mut().map(|g| &mut g.open);
            match open {
                Some(Open { dialog: Some(dialog), .. }) if key == KeyCode::Escape => dialog.back(),
                Some(Open { page: Some(page), .. }) if key == KeyCode::Escape => page.press("B"),
                Some(Open { page: Some(_), .. }) => self.page_key(&format!("{key:?}")),
                _ => {}
            }
            self.finish_dialog();
        }
        self.redraw();
        true
    }

    /// A button while a screen is open.
    pub(super) fn dialog_button(&mut self, pressed: Option<Button>) {
        let pad = self.pads.now();
        let menus = self.saved.settings.bindings.for_menus(&pad);
        let both = [Button::LeftThumb, Button::RightThumb];
        let wants_menu = pressed == Some(Button::Mode)
            || pressed.is_some_and(|b| both.contains(&b)) && both.iter().all(|b| pad.buttons.contains(b));
        if wants_menu {
            return self.wish(Wish::Menu(true));
        }
        let name = pressed.and_then(|b| NAMES.iter().find(|n| menus.pad.get(&n.0) == Some(&b))).map(|n| n.1);
        if let (Some(game), Some(screen)) = (&mut self.game, &mut self.screen) {
            if let Some(page) = &game.open.page {
                if let Some(name) = name {
                    page.press(name);
                }
            } else if let Some(dialog) = &mut game.open.dialog {
                match name {
                    Some("A" | "+") => screen.gui.press(Key::Enter),
                    Some("B") => dialog.back(),
                    _ => {}
                }
            }
        }
        self.finish_dialog();
        self.steer_dialog();
        self.redraw();
    }

    /// Moves through a screen with what is held on the gamepad.
    pub(super) fn steer_dialog(&mut self) {
        let Some(key) = self.steer.step(&self.pads.now(), Instant::now()) else { return };
        let (Some(game), Some(screen)) = (&self.game, &mut self.screen) else { return };
        match &game.open.page {
            Some(page) => page.press(match key {
                Key::ArrowUp => "Up",
                Key::ArrowDown => "Down",
                Key::ArrowLeft => "Left",
                _ => "Right",
            }),
            None => {
                screen.gui.focus();
                screen.gui.press(key);
            }
        }
        self.redraw();
    }

    /// Shows something in the corner, if the user wants to see such things.
    pub(super) fn notice(&mut self, title: impl Into<String>, text: impl Into<String>, picture: Option<ColorImage>, is_round: bool) {
        if !self.saved.settings.shows_notices {
            return;
        }
        if let Some(screen) = &mut self.screen {
            screen.notices.tell(Notice { title: title.into(), text: text.into(), picture, is_round });
            screen.window.request_redraw();
        }
    }

    /// What the program has to tell.
    pub(super) fn tell_notices(&mut self, number: u32) {
        let Some(game) = self.open_game(number) else { return };
        let title = game.title.clone();
        let notices = std::mem::take(&mut *game.link.screens.notices.lock().unwrap());
        for notice in notices {
            match notice {
                renegadekernel::Notice::Playing { name, picture } => {
                    let picture = image::load_from_memory(&picture).ok().map(small);
                    self.notice(name, format!("plays {title}"), picture, true);
                }
                renegadekernel::Notice::Picture(pixels) => self.keep_picture(pixels),
                renegadekernel::Notice::Text { title, text } => self.notice(title, text, None, false),
            }
        }
    }

    /// A picture that the program took of itself, which is kept with those that the user took.
    fn keep_picture(&mut self, pixels: Vec<u8>) {
        let Some(picture) = image::RgbaImage::from_raw(PICTURE.0, PICTURE.1, pixels) else { return };
        match save_picture(PICTURE.0, PICTURE.1, &picture) {
            Ok(name) => {
                renegadelog::info!(App, "Saved {name}");
                self.notice("The game saved a picture", "It is with your own", Some(small(picture.into())), false);
            }
            Err(error) => renegadelog::warn!(App, "The picture of the game cannot be saved: {error}"),
        }
    }

    /// The picture that the user just saved.
    pub(super) fn saved_picture(&mut self, width: u32, height: u32, pixels: &[u8]) {
        let picture = image::RgbaImage::from_raw(width, height, pixels.to_vec()).map(|p| small(p.into()));
        self.notice("Picture saved", "Renegade / screenshots", picture, false);
    }

    /// Tells when a gamepad comes and goes while somebody plays.
    pub(super) fn notice_pad(&mut self) {
        let name = self.pads.now().name;
        if self.pad_name == name {
            return;
        }
        let before = std::mem::replace(&mut self.pad_name, name.clone());
        if self.game.is_none() {
            return;
        }
        match (name, before) {
            (Some(name), _) => self.notice("Controller connected", name, None, false),
            (None, Some(name)) => self.notice("Controller disconnected", name, None, false),
            (None, None) => {}
        }
    }

    /// Ends what is open when the game does.
    pub(super) fn close_screens(&mut self) {
        if let Some(game) = &mut self.game {
            if game.open.has_page() {
                *game.link.screens.choice.lock().unwrap() = Some(Choice::Page(Ending::Closed));
            }
            game.open = Open::default();
            game.link.paused.store(false, Ordering::Relaxed);
        }
    }
}
