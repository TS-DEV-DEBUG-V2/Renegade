// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/steer.rs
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

//! Going through menus with a gamepad: the left stick and the four directions both move, and go on moving while they are held.

use std::time::{Duration, Instant};

use egui::Key;
use gilrs::Button;

use crate::input::Pad;

#[derive(Default)]
pub struct Steer {
    /// Where it goes, and when it moves again.
    held: Option<(Key, Instant)>,
}

/// The direction that is held, if it is clearly one.
fn direction(pad: &Pad) -> Option<Key> {
    const TILTED: f32 = 0.55;
    let buttons = [
        (Button::DPadUp, Key::ArrowUp),
        (Button::DPadDown, Key::ArrowDown),
        (Button::DPadLeft, Key::ArrowLeft),
        (Button::DPadRight, Key::ArrowRight),
    ];
    if let Some((_, key)) = buttons.iter().find(|(b, _)| pad.buttons.contains(b)) {
        return Some(*key);
    }
    let [x, y, ..] = pad.axes;
    if x.abs().max(y.abs()) < TILTED {
        return None;
    }
    Some(match (x.abs() > y.abs(), x > 0.0, y > 0.0) {
        (true, true, _) => Key::ArrowRight,
        (true, false, _) => Key::ArrowLeft,
        (false, _, true) => Key::ArrowUp,
        (false, _, false) => Key::ArrowDown,
    })
}

impl Steer {
    /// The key to press now. Has to be asked again at `due` while something is held.
    pub fn step(&mut self, pad: &Pad, now: Instant) -> Option<Key> {
        const FIRST: Duration = Duration::from_millis(380);
        const NEXT: Duration = Duration::from_millis(95);
        let Some(key) = direction(pad) else {
            self.held = None;
            return None;
        };
        let wait = match self.held {
            Some((before, _)) if before != key => FIRST,
            None => FIRST,
            Some((_, due)) if due <= now => NEXT,
            Some(_) => return None,
        };
        self.held = Some((key, now + wait));
        Some(key)
    }

    pub fn due(&self) -> Option<Instant> {
        self.held.map(|h| h.1)
    }

    pub fn stop(&mut self) {
        self.held = None;
    }
}

#[test]
fn sticks_move_like_buttons_and_repeat() {
    let (mut steer, start) = (Steer::default(), Instant::now());
    let at = |ms| start + Duration::from_millis(ms);
    let mut pad = Pad::default();
    assert_eq!(steer.step(&pad, start), None);
    pad.axes[1] = -0.9;
    assert_eq!(steer.step(&pad, at(0)), Some(Key::ArrowDown));
    assert_eq!(steer.step(&pad, at(100)), None);
    assert_eq!(steer.step(&pad, at(400)), Some(Key::ArrowDown));
    assert_eq!(steer.step(&pad, at(450)), None);
    assert_eq!(steer.step(&pad, at(500)), Some(Key::ArrowDown));
    pad.axes[1] = 0.1;
    assert_eq!((steer.step(&pad, at(510)), steer.due()), (None, None));
    pad.buttons.push(Button::DPadLeft);
    assert_eq!(steer.step(&pad, at(520)), Some(Key::ArrowLeft));
}
