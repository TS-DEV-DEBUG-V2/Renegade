// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/input.rs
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

//! Keyboards and gamepads, and which of their buttons stand for which ones of the console.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gilrs::{Axis, Button, EventType, Gilrs};
use renegadekernel::{button, Controller, Motion};
use serde::{Deserialize, Serialize};
use winit::keyboard::KeyCode;

use crate::players::Crowd;
use crate::rumble::Rumble;
use crate::sensors::Sensors;

/// Everything on the console's controller that can be pressed or tilted.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Control {
    A,
    B,
    X,
    Y,
    Up,
    Down,
    Left,
    Right,
    L,
    R,
    ZL,
    ZR,
    Plus,
    Minus,
    LeftStick,
    RightStick,
    LeftUp,
    LeftDown,
    LeftLeft,
    LeftRight,
    RightUp,
    RightDown,
    RightLeft,
    RightRight,
    /// While it is held, the sticks turn the console instead.
    Tilt,
    Shake,
}

use Control::*;

impl Control {
    pub const ALL: [Control; 26] = [
        A, B, X, Y, Up, Down, Left, Right, L, R, ZL, ZR, Plus, Minus, LeftStick, RightStick, LeftUp, LeftDown, LeftLeft,
        LeftRight, RightUp, RightDown, RightLeft, RightRight, Tilt, Shake,
    ];

    pub fn name(self) -> &'static str {
        match self {
            A => "A",
            B => "B",
            X => "X",
            Y => "Y",
            Up => "Up",
            Down => "Down",
            Left => "Left",
            Right => "Right",
            L => "L",
            R => "R",
            ZL => "ZL",
            ZR => "ZR",
            Plus => "Plus",
            Minus => "Minus",
            LeftStick => "Press left stick",
            RightStick => "Press right stick",
            LeftUp => "Left stick up",
            LeftDown => "Left stick down",
            LeftLeft => "Left stick left",
            LeftRight => "Left stick right",
            RightUp => "Right stick up",
            RightDown => "Right stick down",
            RightLeft => "Right stick left",
            RightRight => "Right stick right",
            Tilt => "Hold to tilt",
            Shake => "Shake",
        }
    }

    /// Its bit for the console. Directions of sticks have none.
    fn bit(self) -> Option<u64> {
        Some(match self {
            A => button::A,
            B => button::B,
            X => button::X,
            Y => button::Y,
            Up => button::UP,
            Down => button::DOWN,
            Left => button::LEFT,
            Right => button::RIGHT,
            L => button::L,
            R => button::R,
            ZL => button::ZL,
            ZR => button::ZR,
            Plus => button::PLUS,
            Minus => button::MINUS,
            LeftStick => button::LEFT_STICK,
            RightStick => button::RIGHT_STICK,
            _ => return None,
        })
    }

    /// Sticks of gamepads always are the console's sticks.
    pub fn is_direction(self) -> bool {
        self.bit().is_none() && !matches!(self, Tilt | Shake)
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Bindings {
    pub keys: BTreeMap<Control, KeyCode>,
    pub pad: BTreeMap<Control, Button>,
    /// How far a stick can be away from its middle without doing anything, in percent.
    pub dead_zone: u32,
}

impl Default for Bindings {
    fn default() -> Bindings {
        let keys = [
            (A, KeyCode::KeyX),
            (B, KeyCode::KeyZ),
            (X, KeyCode::KeyS),
            (Y, KeyCode::KeyA),
            (Up, KeyCode::ArrowUp),
            (Down, KeyCode::ArrowDown),
            (Left, KeyCode::ArrowLeft),
            (Right, KeyCode::ArrowRight),
            (L, KeyCode::KeyQ),
            (R, KeyCode::KeyW),
            (ZL, KeyCode::Digit1),
            (ZR, KeyCode::Digit2),
            (Plus, KeyCode::Enter),
            (Minus, KeyCode::Backspace),
            (LeftStick, KeyCode::KeyU),
            (RightStick, KeyCode::KeyR),
            (LeftUp, KeyCode::KeyI),
            (LeftDown, KeyCode::KeyK),
            (LeftLeft, KeyCode::KeyJ),
            (LeftRight, KeyCode::KeyL),
            (RightUp, KeyCode::KeyT),
            (RightDown, KeyCode::KeyG),
            (RightLeft, KeyCode::KeyF),
            (RightRight, KeyCode::KeyH),
            (Tilt, KeyCode::KeyV),
            (Shake, KeyCode::Space),
        ];
        // By where they are: the console's A is on the right, where others have B or a circle.
        let pad = [
            (A, Button::East),
            (B, Button::South),
            (X, Button::North),
            (Y, Button::West),
            (Up, Button::DPadUp),
            (Down, Button::DPadDown),
            (Left, Button::DPadLeft),
            (Right, Button::DPadRight),
            (L, Button::LeftTrigger),
            (R, Button::RightTrigger),
            (ZL, Button::LeftTrigger2),
            (ZR, Button::RightTrigger2),
            (Plus, Button::Start),
            (Minus, Button::Select),
            (LeftStick, Button::LeftThumb),
            (RightStick, Button::RightThumb),
        ];
        Bindings { keys: keys.into(), pad: pad.into(), dead_zone: 12 }
    }
}

impl Bindings {
    /// Gives keys to what earlier versions did not have, unless they do something else already.
    pub fn complete(&mut self) {
        let usual = Bindings::default();
        for control in [Tilt, Shake] {
            let key = usual.keys[&control];
            if !self.keys.contains_key(&control) && !self.keys.values().any(|&k| k == key) {
                self.keys.insert(control, key);
            }
        }
    }

    /// Each key does one thing only, so whoever had it before loses it.
    pub fn set_key(&mut self, control: Control, key: KeyCode) {
        self.keys.retain(|_, k| *k != key);
        self.keys.insert(control, key);
    }

    pub fn set_pad(&mut self, control: Control, button: Button) {
        self.pad.retain(|_, b| *b != button);
        self.pad.insert(control, button);
    }

    /// The same for menus of Renegade, where the letters on the gamepad count. Only Nintendo has A on the right.
    pub fn for_menus(&self, pad: &Pad) -> Bindings {
        let mut bindings = self.clone();
        let is_like = |name: &String| ["nintendo", "switch", "pro controller", "joy-con"].iter().any(|n| name.to_lowercase().contains(n));
        if pad.name.as_ref().is_some_and(|name| !is_like(name)) {
            bindings.pad.retain(|c, b| !matches!(c, A | B) && !matches!(b, Button::South | Button::East));
            bindings.pad.extend([(A, Button::South), (B, Button::East)]);
        }
        bindings
    }

    /// What is held or tilted now.
    pub fn is_held(&self, control: Control, keys: &[KeyCode], pad: &Pad) -> bool {
        const TILTED: f32 = 0.5;
        let key = self.keys.get(&control).is_some_and(|k| keys.contains(k));
        let [left_x, left_y, right_x, right_y] = pad.axes;
        let tilt = match control {
            LeftUp => left_y,
            LeftDown => -left_y,
            LeftLeft => -left_x,
            LeftRight => left_x,
            RightUp => right_y,
            RightDown => -right_y,
            RightLeft => -right_x,
            RightRight => right_x,
            _ => 0.0,
        };
        key || tilt > TILTED || self.pad.get(&control).is_some_and(|b| pad.buttons.contains(b))
    }

    /// The state for the console. Touches are not known here.
    pub fn controller(&self, keys: &[KeyCode], pad: &Pad) -> Controller {
        const FULL: f32 = 32767.0;
        let key = |c: Control| self.keys.get(&c).is_some_and(|k| keys.contains(k)) as i32 as f32;
        let stick = |x: f32, y: f32, [up, down, left, right]: [Control; 4]| {
            // Evenly in all directions, and without a jump at the edge of the dead zone.
            let (tilt, dead) = (x.hypot(y), self.dead_zone.min(90) as f32 / 100.0);
            let scale = if tilt <= dead { 0.0 } else { ((tilt - dead) / (1.0 - dead)).min(1.0) / tilt };
            let (x, y) = (x * scale + key(right) - key(left), y * scale + key(up) - key(down));
            // Two keys at once are no further than one.
            let size = x.hypot(y).max(1.0);
            ((x / size * FULL) as i32, (y / size * FULL) as i32)
        };
        let [left_x, left_y, right_x, right_y] = pad.axes;
        let held = |c: &Control| !c.is_direction() && self.is_held(*c, keys, pad);
        let mut left = stick(left_x, left_y, [LeftUp, LeftDown, LeftLeft, LeftRight]);
        let mut right = stick(right_x, right_y, [RightUp, RightDown, RightLeft, RightRight]);
        let mut turns = [0.0; 3];
        if held(&Tilt) {
            /// As far as hands turn easily, in turns.
            const MOST: f32 = 0.17;
            let part = |v: i32| v as f32 / FULL * MOST;
            // Seen from above, to the right is with the clock, which counts down.
            turns = [part(right.1), part(left.0), -part(right.0)];
            (left, right) = ((0, 0), (0, 0));
        }
        Controller {
            buttons: Control::ALL.iter().filter(|c| held(c)).filter_map(|c| c.bit()).fold(0, |all, bit| all | bit),
            left,
            right,
            touches: Default::default(),
            motion: Motion::Posture { turns, is_shaken: held(&Shake) },
        }
    }
}

/// How a key is called, for people.
pub fn key_name(key: KeyCode) -> String {
    let name = format!("{key:?}");
    match key {
        KeyCode::ArrowUp => "Up arrow".into(),
        KeyCode::ArrowDown => "Down arrow".into(),
        KeyCode::ArrowLeft => "Left arrow".into(),
        KeyCode::ArrowRight => "Right arrow".into(),
        KeyCode::ShiftLeft => "Left Shift".into(),
        KeyCode::ShiftRight => "Right Shift".into(),
        KeyCode::ControlLeft => "Left Ctrl".into(),
        KeyCode::ControlRight => "Right Ctrl".into(),
        _ => name.trim_start_matches("Key").trim_start_matches("Digit").replace("Numpad", "Numpad "),
    }
}

/// How a gamepad's button is called. The four on the right are named by place, as every maker has other letters.
pub fn pad_name(button: Button) -> &'static str {
    match button {
        Button::South => "Bottom",
        Button::East => "Right",
        Button::North => "Top",
        Button::West => "Left",
        Button::C => "C",
        Button::Z => "Z",
        Button::LeftTrigger => "LB",
        Button::RightTrigger => "RB",
        Button::LeftTrigger2 => "LT",
        Button::RightTrigger2 => "RT",
        Button::Select => "Select",
        Button::Start => "Start",
        Button::Mode => "Home",
        Button::LeftThumb => "Left stick",
        Button::RightThumb => "Right stick",
        Button::DPadUp => "D-pad up",
        Button::DPadDown => "D-pad down",
        Button::DPadLeft => "D-pad left",
        Button::DPadRight => "D-pad right",
        Button::Unknown => "Unknown",
    }
}

/// The gamepad that was used last.
#[derive(Clone, Default, Debug)]
pub struct Pad {
    pub name: Option<String>,
    pub buttons: Vec<Button>,
    /// Left x and y, right x and y, from -1 to 1, right and up.
    pub axes: [f32; 4],
}

/// Shared with the thread that listens to gamepads.
#[derive(Clone, Default)]
pub struct Pads {
    now: Arc<Mutex<Pad>>,
    pub rumble: Rumble,
    pub sensors: Sensors,
    /// All of them, for more than one player.
    pub crowd: Crowd,
}

impl Pads {
    pub fn now(&self) -> Pad {
        self.now.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Listens from now on. `changed` gets the button that was just pressed, if it was one.
    pub fn listen(&self, changed: impl Fn(Option<Button>) -> bool + Send + 'static) {
        let shared = self.clone();
        let started = std::thread::Builder::new().name("gamepads".into()).spawn(move || listen(&shared, changed));
        if let Err(error) = started {
            renegadelog::warn!(Input, "Gamepads do not work: {error}");
        }
    }
}

fn listen(shared: &Pads, changed: impl Fn(Option<Button>) -> bool) {
    const PATIENCE: Duration = Duration::from_secs(2);
    let mut gilrs = match Gilrs::new() {
        Ok(gilrs) => gilrs,
        Err(error) => return renegadelog::warn!(Input, "Gamepads do not work: {error}"),
    };
    let mut current = None;
    for (id, pad) in gilrs.gamepads() {
        renegadelog::info!(Input, "Starting using \"{}\"", pad.name());
        current = Some(id);
    }
    // The one whose motors and sensors are used.
    let mut ready = None;
    let mut told = false;
    loop {
        // The first round tells about gamepads that were there from the start.
        let event = if told { gilrs.next_event_blocking(Some(PATIENCE)) } else { None };
        if told && event.is_none() {
            continue;
        }
        told = true;
        let mut pressed = None;
        if let Some(event) = event {
            match event.event {
                EventType::Connected => {
                    renegadelog::info!(Input, "Starting using \"{}\"", gilrs.gamepad(event.id).name());
                    current = Some(event.id);
                }
                EventType::Disconnected => {
                    renegadelog::info!(Input, "\"{}\" was disconnected", gilrs.gamepad(event.id).name());
                    if current == Some(event.id) {
                        current = gilrs.gamepads().map(|(id, _)| id).find(|&id| id != event.id);
                    }
                }
                EventType::ButtonPressed(button, _) => (current, pressed) = (Some(event.id), Some(button)),
                _ => {}
            }
        }
        if current != ready {
            ready = current;
            shared.rumble.attach(&mut gilrs, current);
            if let Some(pad) = current.and_then(|id| gilrs.connected_gamepad(id)) {
                shared.sensors.look(pad.vendor_id());
            }
        }
        shared.crowd.look(&mut gilrs, read);
        let state = current.and_then(|id| gilrs.connected_gamepad(id)).map(read);
        *shared.now.lock().unwrap_or_else(PoisonError::into_inner) = state.unwrap_or_default();
        if !changed(pressed) {
            // The window is gone.
            return;
        }
    }
}

fn read(pad: gilrs::Gamepad) -> Pad {
    let all = [
        Button::South, Button::East, Button::North, Button::West, Button::C, Button::Z, Button::LeftTrigger,
        Button::LeftTrigger2, Button::RightTrigger, Button::RightTrigger2, Button::Select, Button::Start, Button::Mode,
        Button::LeftThumb, Button::RightThumb, Button::DPadUp, Button::DPadDown, Button::DPadLeft, Button::DPadRight,
    ];
    Pad {
        name: Some(pad.name().to_string()),
        buttons: all.into_iter().filter(|&b| pad.is_pressed(b)).collect(),
        axes: [Axis::LeftStickX, Axis::LeftStickY, Axis::RightStickX, Axis::RightStickY].map(|a| pad.value(a)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_go_by_the_letters() {
        let pad = |name: &str| Pad { name: Some(name.into()), ..Pad::default() };
        let of = |name| {
            let bindings = Bindings::default().for_menus(&pad(name));
            (bindings.pad[&A], bindings.pad[&B])
        };
        assert_eq!(of("Xbox 360 Controller for Windows"), (Button::South, Button::East));
        assert_eq!(of("Nintendo Switch Pro Controller"), (Button::East, Button::South));
        assert_eq!(Bindings::default().for_menus(&Pad::default()), Bindings::default());
    }

    #[test]
    fn keys_and_sticks_become_one_controller() {
        let b = Bindings::default();
        let mut pad = Pad { buttons: vec![Button::East], axes: [0.05, 0.05, 0.0, -1.0], ..Pad::default() };
        let c = b.controller(&[KeyCode::KeyZ, KeyCode::KeyI, KeyCode::KeyL], &pad);
        assert_eq!(c.buttons, button::A | button::B);
        assert_eq!(c.left, (23169, 23169), "a corner is as far as an edge");
        assert_eq!(c.right, (0, -32767));
        pad.axes = [0.05, 0.05, 0.0, 0.0];
        assert_eq!(b.controller(&[], &pad).left, (0, 0), "inside of the dead zone");
        pad.axes[0] = 0.56;
        let half = b.controller(&[], &pad).left.0;
        assert!((15000..18000).contains(&half), "{half}");
    }

    #[test]
    fn sticks_turn_the_console() {
        let b = Bindings::default();
        let pad = Pad { axes: [0.0, 0.0, 1.0, 0.0], ..Pad::default() };
        let c = b.controller(&[KeyCode::KeyV, KeyCode::Space], &pad);
        let Motion::Posture { turns, is_shaken } = c.motion else { panic!("no posture") };
        assert!(turns[2] < -0.1 && turns[0] == 0.0 && is_shaken && c.right == (0, 0), "{c:?}");
        assert_eq!(b.controller(&[], &pad).motion, Motion::default());
    }

    #[test]
    fn new_controls_get_keys_that_are_free() {
        let mut b = Bindings::default();
        b.keys.remove(&Shake);
        b.set_key(A, KeyCode::KeyV);
        b.complete();
        assert_eq!((b.keys.get(&Shake), b.keys.get(&Tilt)), (Some(&KeyCode::Space), None));
    }

    #[test]
    fn a_key_does_one_thing() {
        let mut b = Bindings::default();
        b.set_key(Control::B, KeyCode::KeyX);
        assert_eq!((b.keys.get(&Control::A), b.keys.get(&Control::B)), (None, Some(&KeyCode::KeyX)));
        let text = serde_json::to_string(&b).unwrap();
        assert_eq!(serde_json::from_str::<Bindings>(&text).unwrap(), b);
    }
}
