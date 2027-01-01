// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/screens.rs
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


//! Screens of the system that programs open and wait for: who plays, error messages, controllers and web pages. Somebody
//! else shows them. This only knows what is on them, and what the program gets for an answer.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::controllers::{self, Wanted};
use super::error_text::Trouble;
use super::keyboard::{Answers, Events};
use super::library::signal;
use super::pages::{self, Ending, PageWish};
use super::players::{self, Choosing};
use crate::Process;

#[derive(Clone)]
pub enum Screen {
    Players(Choosing),
    Trouble(Trouble),
    Controllers(Wanted),
    Page(PageWish),
}

/// What somebody did with a screen.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Choice {
    /// Went back.
    Closed,
    /// Who plays.
    Player([u8; 16]),
    /// Goes on without a user.
    Nobody,
    /// Is done with an error message, or has the controllers ready.
    Fine,
    /// How a web page ended.
    Page(Ending),
}

impl Screen {
    /// What the program gets.
    fn answer(&self, choice: &Choice, players: (u32, u32)) -> Option<Vec<u8>> {
        match self {
            Screen::Players(_) => Some(players::answer(choice)),
            Screen::Trouble(_) => None,
            Screen::Controllers(wanted) => Some(controllers::answer(wanted, choice, players)),
            Screen::Page(wish) => {
                let closed = Ending::Closed;
                Some(pages::answer(wish, if let Choice::Page(ending) = choice { ending } else { &closed }))
            }
        }
    }

    /// What happens when nobody would see it.
    fn likely(&self, p: &Process) -> Choice {
        match self {
            Screen::Players(_) => Choice::Player(p.system.users.playing().id),
            Screen::Trouble(_) | Screen::Controllers(_) => Choice::Fine,
            Screen::Page(_) => Choice::Closed,
        }
    }
}

#[derive(Clone)]
struct Open {
    number: u32,
    screen: Screen,
    answers: Rc<RefCell<Answers>>,
    events: Events,
}

/// Something that consoles tell in a corner while the program goes on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Notice {
    /// This user was opened by the program.
    Playing { name: String, picture: std::sync::Arc<[u8]> },
    /// The program kept a picture of the size in [`super::album`], as red, green, blue and alpha.
    Picture(Vec<u8>),
    /// A few words, and more below them.
    Text { title: String, text: String },
}

#[derive(Default)]
pub struct Screens {
    /// Whether there is somebody to look. Otherwise every screen gets an answer at once.
    pub is_shown: bool,
    /// The last user of whom was told that they play.
    pub(super) playing: Option<[u8; 16]>,
    open: Option<Open>,
    notices: VecDeque<Notice>,
}

impl Process {
    /// Opens a screen, or answers at once if nobody would see it.
    pub(super) fn show_screen(&mut self, screen: Screen, answers: Rc<RefCell<Answers>>, events: Events) {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let likely = (!self.system.screens.is_shown).then(|| screen.likely(self));
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        self.system.screens.open = Some(Open { number, screen, answers, events });
        if let Some(choice) = likely {
            self.answer_screen(choice);
        }
    }

    /// Whether somebody answers screens with [`Process::answer_screen`].
    pub fn show_screens(&mut self, is_shown: bool) {
        self.system.screens.is_shown = is_shown;
    }

    /// The screen that waits for an answer, and its number, which is different for each.
    pub fn screen(&self) -> Option<(u32, &Screen)> {
        self.system.screens.open.as_ref().map(|o| (o.number, &o.screen))
    }

    pub fn answer_screen(&mut self, choice: Choice) {
        let Some(open) = self.system.screens.open.take() else { return };
        let mut answers = open.answers.borrow_mut();
        if let Some(answer) = open.screen.answer(&choice, (self.system.npads.players(), self.system.npads.first())) {
            answers.outputs.push_back(answer);
            signal(self, open.events.output);
        }
        answers.is_done = true;
        signal(self, open.events.changed);
    }

    /// Something to tell, for whoever shows it.
    pub(crate) fn tell(&mut self, notice: Notice) {
        /// Nobody may be there to take them.
        const MOST: usize = 16;
        self.system.screens.notices.truncate(MOST - 1);
        self.system.screens.notices.push_back(notice);
    }

    pub fn take_notice(&mut self) -> Option<Notice> {
        self.system.screens.notices.pop_front()
    }
}
