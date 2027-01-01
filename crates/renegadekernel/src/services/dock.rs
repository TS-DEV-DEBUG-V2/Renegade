// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/dock.rs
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

//! Whether the console is in its dock, which programs can ask, and are told when it changes.
//!
//! In the dock the GPU is faster, so programs draw larger pictures.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{Object, Process};

static IS_DOCKED: AtomicBool = AtomicBool::new(false);

/// May change while programs run.
pub fn set_docked(is_docked: bool) {
    IS_DOCKED.store(is_docked, Ordering::Relaxed);
}

/// What programs get from the applet manager.
const MODE_CHANGED: u32 = 30;
const SPEED_CHANGED: u32 = 31;

pub struct Dock {
    pub is_docked: bool,
    /// Messages that the program did not take yet.
    messages: VecDeque<u32>,
    /// For messages, and for another size of pictures.
    message_events: Vec<Object>,
    size_events: Vec<Object>,
}

impl Default for Dock {
    fn default() -> Dock {
        let is_docked = IS_DOCKED.load(Ordering::Relaxed);
        Dock { is_docked, messages: VecDeque::new(), message_events: Vec::new(), size_events: Vec::new() }
    }
}

impl Dock {
    /// The size in which programs should draw.
    pub fn size(&self) -> (u32, u32) {
        if self.is_docked { (1920, 1080) } else { (1280, 720) }
    }

    /// Which clocks the processor, the GPU and memory have.
    pub fn speeds(&self) -> u32 {
        if self.is_docked { 0x0001_0000 } else { 0x0002_0003 }
    }

    pub fn hear(&mut self, event: Object) {
        self.message_events.push(event);
    }

    pub fn hear_size(&mut self, event: Object) {
        self.size_events.push(event);
    }

    pub fn has_message(&self) -> bool {
        !self.messages.is_empty()
    }

    pub fn message(&mut self) -> Option<u32> {
        self.messages.pop_front()
    }

    /// Takes the new place, and returns who wants to know.
    fn turn(&mut self, is_docked: bool) -> Vec<Object> {
        if self.is_docked == is_docked {
            return Vec::new();
        }
        self.is_docked = is_docked;
        // Only the last change counts.
        self.messages = VecDeque::from([MODE_CHANGED, SPEED_CHANGED]);
        self.message_events.iter().chain(&self.size_events).copied().collect()
    }
}

impl Process {
    /// Tells the program if somebody moved the console.
    pub(crate) fn follow_dock(&mut self) {
        let is_docked = IS_DOCKED.load(Ordering::Relaxed);
        let events = self.system.dock.turn(is_docked);
        if !events.is_empty() {
            renegadelog::info!(Service, "The console is {} now", if is_docked { "docked" } else { "in your hands" });
        }
        for event in events {
            self.signal_known(event);
        }
    }

    /// Signals an event that may be from a time after the state that was loaded.
    pub(super) fn signal_known(&mut self, event: Object) {
        if matches!(event, Object::Event(i) if i < self.events.len()) {
            self.signal(Some(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_hear_of_it_once() {
        let mut dock = Dock { is_docked: false, ..Dock::default() };
        dock.hear(Object::Event(3));
        dock.hear_size(Object::Event(5));
        assert!(dock.turn(false).is_empty() && !dock.has_message());
        assert_eq!((dock.turn(true).len(), dock.size()), (2, (1920, 1080)));
        assert!(dock.turn(true).is_empty());
        assert_eq!([dock.message(), dock.message(), dock.message()], [Some(MODE_CHANGED), Some(SPEED_CHANGED), None]);
        assert_eq!((dock.turn(false).len(), dock.size()), (2, (1280, 720)));
    }
}
