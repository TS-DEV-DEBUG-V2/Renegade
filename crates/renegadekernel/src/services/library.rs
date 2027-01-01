// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/library.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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

//! Library applets: the system's own screens, such as the keyboard, that programs open and wait for.
//!
//! Somebody else draws them. Without that, each gives the answer of a user who agrees at once.

use std::cell::RefCell;
use std::rc::Rc;

use super::applet::Parcel;
use super::inline::Inline;
use super::keyboard::{Answers, Asked, Events};
use super::screens::{Choice, Screen};
use super::{controllers, error_text, pages, players};
use super::Simple;
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{Object, Process};

type Bytes = Rc<RefCell<Vec<u8>>>;

const NO_DATA: u32 = 128 | 2 << 9;
const CONTROLLERS: u32 = 0xc;
const ERROR: u32 = 0xe;
const PLAYER_SELECT: u32 = 0x10;
const KEYBOARD: u32 = 0x11;
const MII_EDIT: u32 = 0x12;
const WEB: [u32; 5] = [0x13, 0x14, 0x17, 0x18, 0x19];

pub fn creator(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const MOST: u64 = 64 << 20;
    match request.command {
        0 => {
            let kind = request.u32(0);
            let name = match kind {
                CONTROLLERS => "controllers",
                ERROR => "an error message",
                PLAYER_SELECT => "the choice of a user",
                KEYBOARD => "the keyboard",
                MII_EDIT => "the Mii editor",
                kind if WEB.contains(&kind) => "a web page",
                _ => "something unknown",
            };
            renegadelog::info!(Service, "The program wants to show {name} (applet {kind:#x})");
            let [changed, output, interactive] = [(); 3].map(|()| p.new_event(false));
            // Anything but the whole screen.
            let is_behind = request.u32(4) != 0;
            reply.service(Library { kind, is_behind, changed, output, interactive, ..Library::default() });
        }
        1 | 2 => {}
        10 => {
            let size = request.u64(0).min(MOST) as usize;
            reply.service(Parcel { data: Rc::new(RefCell::new(vec![0; size])), is_open: false });
        }
        // Memory that the program shares. Applets only look at what is there when they start.
        11 | 12 => {
            let size = request.u64(8).min(MOST) as usize;
            let Some(&Object::Shared(i)) = request.handles.first().and_then(|h| p.handles.get(h)) else {
                return Err(result::INVALID_HANDLE);
            };
            let mut data = vec![0; size.min(p.shared[i].size() as usize)];
            p.shared[i].read(0, &mut data);
            reply.service(Parcel { data: Rc::new(RefCell::new(data)), is_open: false });
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

struct Library {
    kind: u32,
    is_behind: bool,
    /// Signaled when it is done, and when there is something to fetch.
    changed: Object,
    output: Object,
    interactive: Object,
    inputs: Vec<Bytes>,
    answers: Rc<RefCell<Answers>>,
    /// A keyboard that stays open behind the program.
    keyboard: Option<Inline>,
}

impl Default for Library {
    fn default() -> Library {
        let none = Object::Event(0);
        Library {
            kind: 0,
            is_behind: false,
            changed: none,
            output: none,
            interactive: none,
            inputs: Vec::new(),
            answers: Rc::default(),
            keyboard: None,
        }
    }
}

pub(super) fn u32_at(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

pub(super) fn signal(p: &mut Process, object: Object) {
    if let Object::Event(i) = object {
        p.events[i] = true;
        p.notify(object);
    }
}

fn clear(p: &mut Process, object: Object) {
    if let Object::Event(i) = object {
        p.events[i] = false;
    }
}

impl Library {
    fn finish(&mut self, p: &mut Process, answer: Option<Vec<u8>>) {
        if let Some(answer) = answer {
            self.answers.borrow_mut().outputs.push_back(answer);
            signal(p, self.output);
        }
        self.answers.borrow_mut().is_done = true;
        signal(p, self.changed);
    }

    fn start(&mut self, p: &mut Process) {
        // The first parcel says which version of the applet the program knows, the second what it wants.
        let input = |i: usize| self.inputs.get(i).map(|d| d.borrow().clone()).unwrap_or_default();
        let wanted = input(1);
        let events = Events { changed: self.changed, output: self.output, interactive: self.interactive };
        let answer = match self.kind {
            CONTROLLERS => {
                // What is on the screen comes after what kind it is.
                let screen = Screen::Controllers(controllers::read(&wanted, &input(2)));
                return p.show_screen(screen, self.answers.clone(), events);
            }
            ERROR => {
                let trouble = error_text::read(&wanted);
                renegadelog::warn!(Service, "The program shows error {}: \"{}\"", trouble.code, trouble.text);
                return p.show_screen(Screen::Trouble(trouble), self.answers.clone(), events);
            }
            PLAYER_SELECT if players::is_choice(&wanted) => {
                let screen = Screen::Players(players::read(&wanted, p.system.users.all()));
                return p.show_screen(screen, self.answers.clone(), events);
            }
            PLAYER_SELECT => Some([&[0; 8][..], &p.system.users.playing().id].concat()),
            KEYBOARD => {
                if self.is_behind {
                    self.keyboard = Some(Inline::new(self.answers.clone(), events));
                    return;
                }
                return p.ask(Asked::new(&wanted, &input(2), self.answers.clone(), events));
            }
            MII_EDIT => {
                // Cancelled.
                let mut answer = vec![0; 0x100];
                answer[0] = 1;
                Some(answer)
            }
            kind if WEB.contains(&kind) => match pages::read(u32_at(&input(0), 8), &wanted, &p.system.shelf) {
                Ok(wish) => {
                    renegadelog::info!(Service, "The page is \"{}\"", wish.address);
                    return p.show_screen(Screen::Page(wish), self.answers.clone(), events);
                }
                Err(what) => {
                    renegadelog::warn!(Service, "The program wants to show {what}");
                    Some(pages::closed(u32_at(&input(0), 8), &wanted))
                }
            },
            _ => None,
        };
        self.finish(p, answer);
    }
}

impl Service for Library {
    fn name(&self) -> &'static str {
        "library applet"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        let parcel = |data: Vec<u8>| Parcel { data: Rc::new(RefCell::new(data)), is_open: false };
        let given = || request.objects.first().and_then(|o| o.borrow().parcel());
        match request.command {
            0 => reply.copy(self.changed),
            1 => reply.u8(self.answers.borrow().is_done as u8),
            10 => self.start(p),
            // The program has had enough.
            20 | 25 if p.question().is_some() => p.answer_keyboard(None),
            20 | 25 if p.screen().is_some() => p.answer_screen(Choice::Closed),
            20 | 25 => self.finish(p, None),
            // Whether it went well, and rules for what goes on behind it.
            30 | 50 | 60 | 90 | 150 => {}
            100 | 102 => self.inputs.push(given().ok_or(NO_DATA)?),
            101 => {
                let mut answers = self.answers.borrow_mut();
                let data = answers.outputs.pop_front().ok_or(NO_DATA)?;
                if answers.outputs.is_empty() {
                    clear(p, self.output);
                }
                reply.service(parcel(data));
            }
            103 => {
                let answer = given().ok_or(NO_DATA)?;
                match &mut self.keyboard {
                    Some(keyboard) => keyboard.request(p, &answer.borrow()),
                    None => p.text_checked(&answer.borrow()),
                }
            }
            104 => {
                let mut answers = self.answers.borrow_mut();
                let data = answers.interactive.pop_front().ok_or(NO_DATA)?;
                if answers.interactive.is_empty() {
                    clear(p, self.interactive);
                }
                reply.service(parcel(data));
            }
            105 => reply.copy(self.output),
            106 => reply.copy(self.interactive),
            110 => reply.u8(0),
            120 => {
                reply.u32(self.kind);
                reply.u32(0);
            }
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

/// `appletAE`, which applets use instead. Programs that ask for it get the same as others.
pub fn entry(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        100 | 200 | 201 | 300 | 350 => reply.service(Simple { name: "applet proxy", run: super::applet::proxy }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
