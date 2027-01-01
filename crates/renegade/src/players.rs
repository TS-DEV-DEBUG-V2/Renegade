// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/players.rs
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

//! Who plays with what, when more than one person plays here.

use std::sync::{Arc, Mutex, PoisonError};

use gilrs::{GamepadId, Gilrs};
use renegadekernel::{Controller, Vibration, MOST_PLAYERS};
use serde::{Deserialize, Serialize};
use winit::keyboard::KeyCode;

use crate::input::{Bindings, Pad};
use crate::rumble::Rumble;

/// What somebody who plays alone holds, as far as games can tell.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    #[default]
    Console,
    Pro,
    Pair,
}

impl Hold {
    pub fn kind(self) -> renegadekernel::Hold {
        match self {
            Hold::Console => renegadekernel::Hold::Console,
            Hold::Pro => renegadekernel::Hold::Pro,
            Hold::Pair => renegadekernel::Hold::Pair,
        }
    }
}

/// What one player uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Seat {
    pub has_keys: bool,
    /// Which gamepad, in the order in which they were connected.
    pub pad: Option<usize>,
}

/// Gives everybody something to play with. The first player has the keyboard, and a gamepad only if there is one for everyone.
pub fn seats(players: u32, pads: usize) -> Vec<Seat> {
    let players = (players as usize).clamp(1, MOST_PLAYERS);
    let first = (pads < players) as usize;
    (0..players).map(|i| Seat { has_keys: i == 0, pad: i.checked_sub(first).filter(|&pad| pad < pads) }).collect()
}

/// What a player has, for people.
pub fn name(seat: Seat, pads: &[Pad]) -> Option<String> {
    let pad = seat.pad.and_then(|i| pads.get(i)).and_then(|pad| pad.name.clone());
    pad.or(seat.has_keys.then(|| "Keyboard".into()))
}

/// How many can play with what is connected.
pub fn most(pads: usize) -> u32 {
    (pads + 1).min(MOST_PLAYERS) as u32
}

/// What everybody holds down now.
pub fn controllers(players: u32, bindings: &Bindings, keys: &[KeyCode], pads: &[Pad]) -> Vec<Controller> {
    let nothing = Pad::default();
    let of = |seat: Seat| {
        let pad = seat.pad.and_then(|i| pads.get(i)).unwrap_or(&nothing);
        bindings.controller(if seat.has_keys { keys } else { &[] }, pad)
    };
    seats(players, pads.len()).into_iter().map(of).collect()
}

/// How each gamepad shakes. Those without a player do not.
fn felt(players: &[Vibration], pads: usize) -> Vec<Vibration> {
    let seats = seats(players.len() as u32, pads);
    let player = |pad| seats.iter().position(|seat| seat.pad == Some(pad)).and_then(|i| players.get(i));
    (0..pads).map(|pad| player(pad).copied().unwrap_or_default()).collect()
}

/// Every gamepad that is connected, and not only the one that was used last.
#[derive(Clone, Default)]
pub struct Crowd(Arc<Mutex<Vec<One>>>);

struct One {
    id: GamepadId,
    pad: Pad,
    rumble: Rumble,
}

impl Crowd {
    fn all(&self) -> std::sync::MutexGuard<'_, Vec<One>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn now(&self) -> Vec<Pad> {
        self.all().iter().map(|one| one.pad.clone()).collect()
    }

    /// Only the thread that listens to gamepads can do this.
    pub fn look(&self, gilrs: &mut Gilrs, read: impl Fn(gilrs::Gamepad) -> Pad) {
        let mut all = self.all();
        all.retain(|one| gilrs.connected_gamepad(one.id).is_some());
        let new: Vec<GamepadId> = gilrs.gamepads().map(|g| g.0).filter(|id| all.iter().all(|one| one.id != *id)).collect();
        for id in new {
            let rumble = Rumble::default();
            rumble.attach(gilrs, Some(id));
            all.push(One { id, pad: Pad::default(), rumble });
        }
        for one in all.iter_mut() {
            one.pad = gilrs.connected_gamepad(one.id).map(&read).unwrap_or_default();
        }
    }

    /// Shakes what each player holds.
    pub fn shake(&self, players: &[Vibration]) {
        let all = self.all();
        for (one, vibration) in all.iter().zip(felt(players, all.len())) {
            one.rumble.set(vibration);
        }
    }
}

/// Stops the motors however a game ends.
pub struct Still(pub Crowd);

impl Drop for Still {
    fn drop(&mut self) {
        self.0.shake(&[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_gets_something() {
        let pads = |players, pads| seats(players, pads).iter().map(|s| s.pad).collect::<Vec<_>>();
        assert_eq!(pads(1, 0), [None]);
        assert_eq!(pads(1, 1), [Some(0)]);
        assert_eq!(pads(2, 1), [None, Some(0)], "one has the keyboard and the other the gamepad");
        assert_eq!(pads(2, 2), [Some(0), Some(1)]);
        assert_eq!(pads(4, 2), [None, Some(0), Some(1), None]);
        assert_eq!((seats(99, 0).len(), most(1), most(20)), (MOST_PLAYERS, 2, 8));
        assert!(seats(3, 3).iter().skip(1).all(|s| !s.has_keys));
    }

    #[test]
    fn gamepads_shake_for_their_player() {
        let (still, strong) = (Vibration::default(), Vibration { low: 1.0, high: 0.5 });
        assert_eq!(felt(&[still, strong], 1), [strong]);
        assert_eq!(felt(&[still, strong], 3), [still, strong, still]);
        assert_eq!(felt(&[], 2), [still, still], "nobody plays");
    }

    #[test]
    fn keys_only_move_the_first_player() {
        let pad = Pad { name: Some("One".into()), buttons: vec![gilrs::Button::South], ..Pad::default() };
        let all = controllers(2, &Bindings::default(), &[KeyCode::KeyX], &[pad.clone()]);
        let buttons: Vec<u64> = all.iter().map(|c| c.buttons).collect();
        assert_eq!(buttons, [renegadekernel::button::A, renegadekernel::button::B]);
        let names: Vec<_> = seats(3, 1).into_iter().map(|seat| name(seat, &[pad.clone()])).collect();
        assert_eq!(names, [Some("Keyboard".into()), Some("One".into()), None]);
    }
}
