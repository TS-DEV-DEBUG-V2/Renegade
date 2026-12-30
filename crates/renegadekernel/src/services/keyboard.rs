// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/keyboard.rs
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

//! The keyboard on the screen, which programs ask for a text. Somebody else shows it: this only knows the question, and
//! what the program does with the answer.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::inline::Inline;
use super::library::{signal, u32_at};
use crate::{Object, Process};

/// The most bytes of text in an answer.
const MOST: usize = 0x7d4;
/// What gets typed when nobody is there and the program has no suggestion.
const TYPED: &str = "Renegade";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Letters,
    /// Only digits, and maybe these two.
    Numbers([Option<char>; 2]),
}

/// What a program wants to be typed.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Question {
    /// Different for every question.
    pub number: u32,
    pub title: String,
    pub note: String,
    /// Shown while there is no text.
    pub guide: String,
    /// What the button for being done says, if the program has a word for it.
    pub done: String,
    pub text: String,
    /// The length of the text, counted in 16-bit letters.
    pub least: usize,
    pub most: usize,
    pub kind: Kind,
    pub is_secret: bool,
    pub has_lines: bool,
    /// What the program did not like about the last answer.
    pub problem: Option<String>,
}

/// What an applet has for the program.
#[derive(Default)]
pub(super) struct Answers {
    pub outputs: VecDeque<Vec<u8>>,
    pub interactive: VecDeque<Vec<u8>>,
    pub is_done: bool,
}

/// The events that say that there is something new.
#[derive(Clone, Copy)]
pub(super) struct Events {
    pub changed: Object,
    pub output: Object,
    pub interactive: Object,
}

/// A question, and what to do with the answer.
#[derive(Clone)]
pub(super) struct Asked {
    question: Question,
    is_utf8: bool,
    is_checked: bool,
    answers: Rc<RefCell<Answers>>,
    events: Events,
    /// For the kind that stays open behind the program.
    inline: Option<Inline>,
}

#[derive(Default)]
pub struct Keyboard {
    /// Whether there is somebody to ask. Otherwise every question gets an answer at once.
    pub is_shown: bool,
    asked: Option<Asked>,
}

impl Keyboard {
    pub fn question(&self) -> Option<&Question> {
        self.asked.as_ref().map(|a| &a.question)
    }
}

fn number() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn letters(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

/// A text that ends with a zero, or after `most` letters.
pub(super) fn text_at(data: &[u8], at: usize, most: usize) -> String {
    let end = data.len().min(at + most * 2);
    let text: Vec<u16> = letters(data.get(at..end).unwrap_or(&[])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&text)
}

impl Asked {
    /// Reads the settings, whose texts have 16 bits a letter.
    pub fn new(settings: &[u8], shared: &[u8], answers: Rc<RefCell<Answers>>, events: Events) -> Asked {
        const NUMBERS: u32 = 1;
        let is_set = |at: usize| settings.get(at).is_some_and(|&b| b != 0);
        let longest = MOST / 2 - 1;
        let most = match u32_at(settings, 0x3ac) as usize {
            0 => longest,
            most => most.min(longest),
        };
        let (at, size) = (u32_at(settings, 0x3c0) as usize, u32_at(settings, 0x3c4) as usize);
        let suggested = shared.get(at..at.saturating_add(size.saturating_mul(2))).unwrap_or(&[]);
        let suggested: Vec<u16> = letters(suggested).take(most).collect();
        let key = |at| text_at(settings, at, 1).chars().next();
        let question = Question {
            number: number(),
            done: text_at(settings, 0x04, 9),
            title: text_at(settings, 0x24, 65),
            note: text_at(settings, 0xa6, 129),
            guide: text_at(settings, 0x1a8, 257),
            text: String::from_utf16_lossy(&suggested),
            least: (u32_at(settings, 0x3b0) as usize).min(most),
            most,
            kind: if u32_at(settings, 0) == NUMBERS { Kind::Numbers([key(0x16), key(0x18)]) } else { Kind::Letters },
            is_secret: u32_at(settings, 0x3b4) != 0,
            has_lines: is_set(0x3bc),
            problem: None,
        };
        Asked { question, is_utf8: is_set(0x3bd), is_checked: is_set(0x3d0), answers, events, inline: None }
    }

    /// A question of a keyboard that stays open.
    pub fn inline(question: Question, inline: Inline) -> Asked {
        let none = Object::Event(0);
        let events = Events { changed: none, output: none, interactive: none };
        let question = Question { number: number(), ..question };
        Asked { question, is_utf8: false, is_checked: false, answers: Rc::default(), events, inline: Some(inline) }
    }

    /// An answer when nobody is there.
    fn likely(&self) -> String {
        let q = &self.question;
        let usual = if q.kind == Kind::Letters { TYPED } else { "1" };
        let mut text: Vec<u16> = if q.text.is_empty() { usual } else { &q.text }.encode_utf16().take(q.most).collect();
        text.resize(text.len().max(q.least), b'0' as u16);
        String::from_utf16_lossy(&text)
    }

    fn encode(&self, text: &str) -> Vec<u8> {
        let mut bytes: Vec<u8> =
            if self.is_utf8 { text.as_bytes().to_vec() } else { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        bytes.truncate(MOST - 2);
        bytes
    }

    fn finish(self, p: &mut Process, text: Option<&str>) {
        if let Some(inline) = &self.inline {
            return inline.finish(p, text);
        }
        let answer = answer(text.map(|t| self.encode(t)).as_deref());
        let mut answers = self.answers.borrow_mut();
        answers.outputs.push_back(answer);
        answers.is_done = true;
        signal(p, self.events.output);
        signal(p, self.events.changed);
    }
}

/// What the program gets at the end. `None` if the user cancelled.
fn answer(text: Option<&[u8]>) -> Vec<u8> {
    let mut answer = (text.is_none() as u32).to_le_bytes().to_vec();
    answer.extend_from_slice(text.unwrap_or(&[]));
    answer.resize(4 + MOST, 0);
    answer
}

/// A text that the program looks at first. Its size counts the zero at the end, as programs copy no more than that and
/// then read until there is a zero.
fn to_check(mut text: Vec<u8>, is_utf8: bool) -> Vec<u8> {
    text.resize(text.len() + if is_utf8 { 1 } else { 2 }, 0);
    let mut check = (text.len() as u64).to_le_bytes().to_vec();
    check.extend_from_slice(&text);
    check.resize(8 + MOST, 0);
    check
}

impl Process {
    /// Shows a question, or answers it if nobody would see it.
    pub(super) fn ask(&mut self, asked: Asked) {
        let likely = (!self.system.keyboard.is_shown).then(|| asked.likely());
        renegadelog::info!(Service, "The program asks for a text: \"{}\"", asked.question.title);
        self.system.keyboard.asked = Some(asked);
        if let Some(text) = likely {
            renegadelog::info!(Service, "Nobody sees the keyboard, so it answers \"{text}\"");
            self.answer_keyboard(Some(&text));
        }
    }

    /// Whether somebody answers questions for a text with [`Process::answer_keyboard`].
    pub fn show_keyboard(&mut self, is_shown: bool) {
        self.system.keyboard.is_shown = is_shown;
    }

    /// The question that waits for an answer.
    pub fn question(&self) -> Option<&Question> {
        self.system.keyboard.question()
    }

    /// The program does not want an answer any more.
    pub(super) fn withdraw_question(&mut self) {
        self.system.keyboard.asked = None;
    }

    /// Answers the question. `None` cancels it.
    pub fn answer_keyboard(&mut self, text: Option<&str>) {
        let Some(mut asked) = self.system.keyboard.asked.take() else { return };
        let Some(text) = text.filter(|_| asked.is_checked) else { return asked.finish(self, text) };
        // The program looks at it first, and then says what it thinks.
        let check = to_check(asked.encode(text), asked.is_utf8);
        asked.question.text = text.into();
        asked.answers.borrow_mut().interactive.push_back(check);
        signal(self, asked.events.interactive);
        self.system.unchecked = Some(asked);
    }

    /// What the program thinks of an answer.
    pub(super) fn text_checked(&mut self, verdict: &[u8]) {
        const FINE: u32 = 0;
        const SILENT: u32 = 3;
        let Some(mut asked) = self.system.unchecked.take() else { return };
        let what = u32_at(verdict, 0);
        let reason = text_at(verdict, 4, MOST / 2);
        if what != FINE {
            renegadelog::info!(Service, "The program does not accept the text: \"{reason}\"");
        }
        if what == FINE || !self.system.keyboard.is_shown {
            let text = asked.question.text.clone();
            return asked.finish(self, Some(&text));
        }
        asked.question.number = number();
        asked.question.problem = (what != SILENT).then_some(reason);
        self.system.keyboard.asked = Some(asked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_become_a_question() {
        let mut settings = vec![0; 0x4c8];
        let mut put = |at: usize, text: &str| {
            for (i, c) in text.encode_utf16().enumerate() {
                settings[at + i * 2..][..2].copy_from_slice(&c.to_le_bytes());
            }
        };
        put(0x04, "Go");
        put(0x24, "Your name");
        put(0x1a8, "Type here");
        for (at, value) in [(0x3ac, 5u32), (0x3b0, 2), (0x3b4, 1), (0x3c0, 4), (0x3c4, 6)] {
            settings[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        settings[0x3bd] = 1;
        let shared: Vec<u8> = "..Zürich".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let none = Object::Event(0);
        let events = Events { changed: none, output: none, interactive: none };
        let asked = Asked::new(&settings, &shared, Rc::default(), events);
        let q = &asked.question;
        assert_eq!((&q.done[..], &q.title[..], &q.guide[..], &q.text[..]), ("Go", "Your name", "Type here", "Züric"));
        assert_eq!((q.least, q.most, q.kind, q.is_secret, q.has_lines), (2, 5, Kind::Letters, true, false));
        assert_eq!(asked.encode("Zü"), "Zü".as_bytes());
        let done = answer(Some(b"Zu"));
        assert_eq!((&done[..7], done.len()), (&[0, 0, 0, 0, b'Z', b'u', 0][..], 0x7d8));
        assert_eq!(answer(None)[..5], [1, 0, 0, 0, 0]);
        // The size of a text to check has the zero at the end in it.
        let check = to_check(vec![b'Z', 0, b'u', 0], false);
        assert_eq!((&check[..14], check.len()), (&[6, 0, 0, 0, 0, 0, 0, 0, b'Z', 0, b'u', 0, 0, 0][..], 0x7dc));
        assert_eq!(to_check(b"Zu".to_vec(), true)[0], 3);
    }
}
