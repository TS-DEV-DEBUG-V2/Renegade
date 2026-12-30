// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/inline.rs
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

//! The second kind of keyboard, which stays open behind a program while both send each other messages. It appears when
//! the program says so. SDL uses it, and with it a lot of homebrew.

use std::cell::RefCell;
use std::rc::Rc;

use super::keyboard::{text_at, Answers, Asked, Events, Kind, Question};
use super::library::{signal, u32_at};
use crate::Process;

/// The keyboard is there, but nobody sees it.
const HIDDEN: u32 = 1;
const SHOWN: u32 = 3;

/// What it tells the program.
mod reply {
    pub const READY: u32 = 0;
    pub const CHANGED: [u32; 4] = [0x2, 0x7, 0xd, 0xf];
    pub const DONE: [u32; 2] = [0x5, 0x9];
    pub const CANCELLED: u32 = 0x6;
    /// Dictionaries that it does not need any more.
    pub const FREE_DICTIONARY: u32 = 0xa;
    pub const FREE_WORDS: u32 = 0xb;
    pub const FREE_DICTIONARIES: u32 = 0xc;
}

#[derive(Clone)]
pub(super) struct Inline {
    answers: Rc<RefCell<Answers>>,
    events: Events,
    text: String,
    is_utf8: bool,
    /// Messages about changes have one more byte.
    is_longer: bool,
}

impl Inline {
    pub fn new(answers: Rc<RefCell<Answers>>, events: Events) -> Inline {
        Inline { answers, events, text: String::new(), is_utf8: false, is_longer: false }
    }

    fn tell(&self, p: &mut Process, state: u32, kind: u32, data: &[u8]) {
        let mut message = [state, kind].map(u32::to_le_bytes).concat();
        message.extend_from_slice(data);
        self.answers.borrow_mut().interactive.push_back(message);
        signal(p, self.events.interactive);
    }

    /// A text, and numbers about it at the end.
    fn with_text(&self, text: &str, numbers: &[u32]) -> Vec<u8> {
        let (mut data, size): (Vec<u8>, _) = match self.is_utf8 {
            true => (text.into(), 0x7d4),
            false => (text.encode_utf16().flat_map(u16::to_le_bytes).collect(), 0x3ec),
        };
        // There is always a zero at the end.
        data.truncate(size - 2);
        data.resize(size, 0);
        data.extend(numbers.iter().flat_map(|v| v.to_le_bytes()));
        data
    }

    fn tell_change(&self, p: &mut Process, state: u32, text: &str) {
        const NO_WORD: u32 = u32::MAX;
        let length = text.encode_utf16().count() as u32;
        let mut data = self.with_text(text, &[length, NO_WORD, NO_WORD, length]);
        if self.is_longer {
            data.push(0);
        }
        self.tell(p, state, reply::CHANGED[self.is_utf8 as usize | (self.is_longer as usize) << 1], &data);
    }

    /// Something was typed, or it was cancelled.
    pub fn finish(&self, p: &mut Process, text: Option<&str>) {
        let Some(text) = text else { return self.tell(p, HIDDEN, reply::CANCELLED, &[]) };
        self.tell_change(p, HIDDEN, text);
        let length = text.encode_utf16().count() as u32;
        self.tell(p, HIDDEN, reply::DONE[self.is_utf8 as usize], &self.with_text(text, &[length]));
    }

    /// A message from the program.
    pub fn request(&mut self, p: &mut Process, message: &[u8]) {
        let data = message.get(4..).unwrap_or(&[]);
        match u32_at(message, 0) {
            0x4 => {
                p.withdraw_question();
                self.answers.borrow_mut().is_done = true;
                signal(p, self.events.changed);
            }
            0x6 => self.tell(p, HIDDEN, reply::FREE_WORDS, &[]),
            0x7 => self.tell(p, HIDDEN, reply::FREE_DICTIONARY, &[]),
            0xa => self.update(p, data),
            0xb | 0xc => self.tell(p, HIDDEN, reply::FREE_DICTIONARIES, &[]),
            0xd => self.is_longer = data.first().is_some_and(|&b| b != 0),
            0xe => {}
            other => renegadelog::warn!(Service, "The keyboard does not know the request {other:#x}"),
        }
    }

    fn update(&mut self, p: &mut Process, data: &[u8]) {
        const START: u32 = 1;
        const APPEAR: u32 = 4;
        const TEXT: u32 = 8;
        const UTF8: u32 = 0x20;
        const DISAPPEAR: u32 = 0x80;
        let changed = u32_at(data, 8);
        if changed & UTF8 != 0 {
            self.is_utf8 = data.get(0x45c).is_some_and(|&b| b != 0);
        }
        if changed & START != 0 {
            self.tell(p, HIDDEN, reply::READY, &[]);
        }
        if changed & TEXT != 0 {
            self.text = text_at(data, 0x68, 0x3f4 / 2);
        }
        if changed & DISAPPEAR != 0 {
            p.withdraw_question();
        }
        if changed & APPEAR != 0 {
            // Its own way to say what is wanted, with less in it. Below zero is no limit.
            let limit = |at| u32_at(data, at) as i32;
            let most = if limit(0x40) > 0 { limit(0x40) as usize } else { usize::MAX }.min(0x3ec / 2 - 1);
            let key = |at| text_at(data, at, 1).chars().next();
            let question = Question {
                done: text_at(data, 0x24, 9),
                text: self.text.clone(),
                most,
                least: (limit(0x44).max(0) as usize).min(most),
                kind: if u32_at(data, 0x20) == 1 { Kind::Numbers([key(0x36), key(0x38)]) } else { Kind::Letters },
                has_lines: data.get(0x48).is_some_and(|&b| b != 0),
                ..Question::default()
            };
            self.tell_change(p, SHOWN, &self.text);
            p.ask(Asked::inline(question, self.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Object;

    #[test]
    fn messages_have_the_right_size() {
        let none = Object::Event(0);
        let events = Events { changed: none, output: none, interactive: none };
        let mut keyboard = Inline::new(Rc::default(), events);
        // Programs look at the size and ignore everything else.
        assert_eq!(keyboard.with_text("Tux", &[3; 4]).len(), 0x3fc);
        assert_eq!(keyboard.with_text("Tux", &[3]).len(), 0x3f0);
        keyboard.is_utf8 = true;
        let long = "ü".repeat(2000);
        assert_eq!(keyboard.with_text(&long, &[3; 4]).len(), 0x7e4);
        let text = keyboard.with_text("Tux", &[3]);
        assert_eq!((&text[..4], text[0x7d4], text.len()), (&b"Tux\0"[..], 3, 0x7d8));
    }
}
