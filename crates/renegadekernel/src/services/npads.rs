// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/npads.rs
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

//! Who plays with which controller: the console itself, or up to eight wireless ones.

use std::sync::atomic::{AtomicBool, Ordering};

use renegadecpu::mem::Shared;

use super::hid::Controller;
use super::motion::Attitude;
use super::vibration::{Motors, Vibration};
use crate::ipc::{Reply, Request};
use crate::svc::result;
use crate::{Object, Process};

/// How many people can play.
pub const MOST_PLAYERS: usize = 8;

/// Whether wireless controllers are pairs of small ones, where the program lets Renegade choose.
static LIKES_PAIRS: AtomicBool = AtomicBool::new(false);
/// Whether somebody who plays alone has a wireless controller, too.
static LIKES_WIRELESS: AtomicBool = AtomicBool::new(false);

/// What people hold.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Hold {
    /// The console with both sides attached. Only for somebody who plays alone, and not in the dock.
    #[default]
    Console,
    /// One large controller.
    Pro,
    /// A small one in each hand.
    Pair,
}

/// May change while programs run.
pub fn set_hold(hold: Hold) {
    LIKES_PAIRS.store(hold == Hold::Pair, Ordering::Relaxed);
    LIKES_WIRELESS.store(hold != Hold::Console, Ordering::Relaxed);
}

/// Styles, as bits.
const FULL: u32 = 1;
const HANDHELD: u32 = 2;
const PAIR: u32 = 4;
const ALL: u32 = 0x1f;

/// Where the console itself is in the list of controllers, and its number for programs.
const CONSOLE_SLOT: usize = 8;
const CONSOLE_ID: u32 = 0x20;
/// What shared memory has for each of them.
const START: usize = 0x9a00;
const SIZE: usize = 0x5000;
const COLORS: usize = 0x08;
const STATES: usize = 0x28;
const STATES_SIZE: usize = 0x350;
const SENSORS: usize = 0x1758;
const SENSORS_SIZE: usize = 0x708;
const KIND: usize = 0x4188;

/// Red, green, blue and how solid: the body and the buttons. All players look different.
const PAINTS: [[u32; 2]; 4] =
    [[0xff2e_22d4, 0xff14_0a46], [0xffd2_7a1e, 0xff46_280a], [0xff3c_b43c, 0xff14_3c14], [0xff1e_b4f0, 0xff0a_3c46]];

/// Somebody after the first player.
#[derive(Default)]
struct Other {
    controller: Controller,
    attitude: Attitude,
    motors: Motors,
}

pub struct Npads {
    others: Vec<Other>,
    /// What the program can deal with.
    styles: u32,
    takes_console: bool,
    /// What each controller is now.
    now: [u32; CONSOLE_SLOT + 1],
    /// Who wants to know when that changes.
    events: Vec<(usize, Object)>,
}

impl Default for Npads {
    fn default() -> Npads {
        let now = [0; CONSOLE_SLOT + 1];
        Npads { others: Vec::new(), styles: ALL, takes_console: true, now, events: Vec::new() }
    }
}

fn slot(id: u32) -> usize {
    if id == CONSOLE_ID { CONSOLE_SLOT } else { (id as usize).min(CONSOLE_SLOT - 1) }
}

impl Npads {
    /// The style of each controller, or 0 where there is none.
    fn wanted(&self, is_docked: bool, hold: Hold) -> [u32; CONSOLE_SLOT + 1] {
        let mut all = [0; CONSOLE_SLOT + 1];
        let has_wireless = self.styles & (FULL | PAIR) != 0;
        let can_hold_console = self.takes_console && self.styles & HANDHELD != 0;
        let is_console = hold == Hold::Console && !is_docked && self.others.is_empty() && can_hold_console;
        if is_console || !has_wireless {
            all[CONSOLE_SLOT] = HANDHELD;
            return all;
        }
        let (first, second) = if hold == Hold::Pair { (PAIR, FULL) } else { (FULL, PAIR) };
        let style = if self.styles & first != 0 { first } else { second };
        all[..=self.others.len()].fill(style);
        all
    }

    /// Who the first player is for programs.
    pub fn first(&self) -> u32 {
        if self.now[CONSOLE_SLOT] != 0 { CONSOLE_ID } else { 0 }
    }

    /// After going back in time, shared memory says something else.
    pub fn forget(&mut self) {
        self.now = [u32::MAX; CONSOLE_SLOT + 1];
    }

    pub fn players(&self) -> u32 {
        1 + self.others.len() as u32
    }

    /// The lights of a player, one bit for each.
    pub fn lights(id: u32) -> u64 {
        const LIGHTS: [u64; MOST_PLAYERS] = [1, 3, 7, 15, 9, 5, 13, 6];
        if id == CONSOLE_ID { 0 } else { LIGHTS[slot(id)] }
    }
}

/// Everything about a controller apart from what is pressed.
fn describe(shared: &Shared, slot: usize, style: u32) {
    let base = START + slot * SIZE;
    shared.write(base, &style.to_le_bytes());
    if style == 0 {
        return;
    }
    let paint = PAINTS[slot % PAINTS.len()];
    // No problem with the color, the color itself, and the same for both sides.
    let colors = [0, paint[0], paint[1], 0, paint[0], paint[1], paint[0], paint[1]];
    let kind: u32 = match style {
        FULL => 1,
        PAIR => 0x30,
        _ => 0x4,
    };
    // Has plus, minus, and the four buttons the usual way around.
    const PROPERTIES: u32 = 0x6800;
    const CHARGED: u32 = 4;
    let more = [kind, 0, PROPERTIES, 0, 0, CHARGED, CHARGED, CHARGED];
    for (at, values) in [(COLORS, colors), (KIND, more)] {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        shared.write(base + at, &bytes);
    }
}

/// Which list of states a style has, and which lists of its sensors.
fn lists(style: u32) -> (usize, &'static [usize]) {
    match style {
        FULL => (0, &[0]),
        HANDHELD => (1, &[1]),
        _ => (2, &[2, 3]),
    }
}

/// Which buttons and sticks are there, and how they are connected.
fn attributes(style: u32) -> u32 {
    // The console and both sides with it, both sides without wires, or just one controller.
    match style {
        FULL => 0x1,
        HANDHELD => 0x3f,
        _ => 0x1 | 0x4 | 0x10,
    }
}

impl Process {
    /// Who plays besides the first player.
    pub fn set_others(&mut self, others: &[Controller]) {
        let others = &others[..others.len().min(MOST_PLAYERS - 1)];
        let known = &mut self.system.npads.others;
        known.resize_with(others.len(), Other::default);
        for (known, new) in known.iter_mut().zip(others) {
            known.controller = *new;
        }
    }

    /// How the controller of somebody after the first player shakes.
    pub fn vibration_of(&self, other: usize) -> Vibration {
        self.system.npads.others.get(other).map_or_else(Vibration::default, |o| o.motors.felt())
    }

    /// The motors that a handle stands for.
    pub(super) fn motors(&mut self, handle: u32) -> &mut Motors {
        let player = (handle >> 8 & 0xff) as usize;
        let system = &mut self.system;
        match player.checked_sub(1).and_then(|i| system.npads.others.get_mut(i)) {
            Some(other) => &mut other.motors,
            None => &mut system.motors,
        }
    }

    /// Reports every controller in shared memory, as the console does for each frame.
    pub(super) fn update_npads(&mut self, sample: u64) {
        let hold = match (LIKES_WIRELESS.load(Ordering::Relaxed), LIKES_PAIRS.load(Ordering::Relaxed)) {
            (false, _) => Hold::Console,
            (true, false) => Hold::Pro,
            (true, true) => Hold::Pair,
        };
        let Some(shared) = self.system.hid.map(|i| self.shared[i].clone()) else { return };
        let system = &mut self.system;
        let wanted = system.npads.wanted(system.dock.is_docked, hold);
        let before = std::mem::replace(&mut system.npads.now, wanted);
        for slot in (0..wanted.len()).filter(|&i| wanted[i] != before[i]) {
            describe(&shared, slot, wanted[slot]);
        }
        let first = (system.controller, &mut system.attitude);
        let others = system.npads.others.iter_mut().map(|o| (o.controller, &mut o.attitude));
        let slots = (0..wanted.len()).filter(|&i| wanted[i] != 0);
        for (slot, (controller, attitude)) in slots.zip(std::iter::once(first).chain(others)) {
            let (base, style) = (START + slot * SIZE, wanted[slot]);
            let (list, sensors) = lists(style);
            controller.report(&shared, base + STATES + list * STATES_SIZE, sample, attributes(style));
            let entry = attitude.report(controller.motion, sample);
            for list in sensors {
                super::motion::write(&shared, base + SENSORS + list * SENSORS_SIZE, &entry, sample);
            }
        }
        if wanted != before {
            for (slot, event) in system.npads.events.clone() {
                if wanted[slot] != before[slot] {
                    self.signal_known(event);
                }
            }
        }
    }
}

/// `SetSupportedNpadStyleSet`.
pub(super) fn set_styles(p: &mut Process, request: &Request) {
    let styles = request.u32(0) & ALL;
    p.system.npads.styles = if styles == 0 { ALL } else { styles };
}

/// `GetSupportedNpadStyleSet`.
pub(super) fn styles(p: &Process, reply: &mut Reply) {
    reply.u32(p.system.npads.styles);
}

/// `SetSupportedNpadIdType`: who can play.
pub(super) fn set_ids(p: &mut Process, request: &Request) -> Result<(), u32> {
    const MOST: u64 = 16;
    let (at, size) = request.input(0);
    let mut ids = vec![0; (size / 4).min(MOST) as usize * 4];
    p.mem.read_bytes(at, &mut ids).map_err(|_| result::INVALID_ADDRESS)?;
    let has_console = ids.chunks_exact(4).any(|id| id == CONSOLE_ID.to_le_bytes());
    // Programs that say nothing take everybody.
    p.system.npads.takes_console = has_console || ids.is_empty();
    Ok(())
}

/// `AcquireNpadStyleSetUpdateEventHandle`.
pub(super) fn style_event(p: &mut Process, request: &Request, reply: &mut Reply) {
    let event = p.new_event(true);
    p.system.npads.events.push((slot(request.u32(0)), event));
    reply.copy(event);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots(pads: &Npads, is_docked: bool, hold: Hold) -> Vec<(usize, u32)> {
        let all = pads.wanted(is_docked, hold);
        (0..all.len()).filter(|&i| all[i] != 0).map(|i| (i, all[i])).collect()
    }

    #[test]
    fn one_player_holds_the_console() {
        let mut pads = Npads::default();
        assert_eq!(slots(&pads, false, Hold::Console), [(8, HANDHELD)]);
        assert_eq!(slots(&pads, true, Hold::Console), [(0, FULL)], "nobody holds a console in its dock");
        assert_eq!(slots(&pads, false, Hold::Pair), [(0, PAIR)]);
        pads.takes_console = false;
        assert_eq!(slots(&pads, false, Hold::Console), [(0, FULL)]);
        pads.styles = HANDHELD;
        assert_eq!(slots(&pads, true, Hold::Pro), [(8, HANDHELD)], "nothing else is there for this program");
    }

    #[test]
    fn more_players_have_their_own() {
        let mut pads = Npads::default();
        pads.others.resize_with(2, Other::default);
        assert_eq!(slots(&pads, false, Hold::Console), [(0, FULL), (1, FULL), (2, FULL)]);
        pads.styles = HANDHELD | PAIR;
        assert_eq!(slots(&pads, false, Hold::Pro), [(0, PAIR), (1, PAIR), (2, PAIR)]);
        assert_eq!((Npads::lights(0), Npads::lights(2), Npads::lights(CONSOLE_ID)), (1, 7, 0));
    }

    #[test]
    fn states_are_where_programs_look() {
        let shared = Shared::new(0x40000);
        describe(&shared, 1, PAIR);
        let (list, sensors) = lists(PAIR);
        let controller = Controller { buttons: 5, left: (100, -100), ..Controller::default() };
        let at = START + SIZE + STATES + list * STATES_SIZE;
        controller.report(&shared, at, 20, attributes(PAIR));
        let word = |at: usize| {
            let mut bytes = [0; 4];
            shared.read(at, &mut bytes);
            u32::from_le_bytes(bytes)
        };
        assert_eq!((word(START), word(START + SIZE), word(START + SIZE + KIND)), (0, PAIR, 0x30));
        // The third of the seventeen entries, after the head of the list.
        let entry = at + 0x20 + 3 * 0x30;
        assert_eq!((word(at + 0x10), word(entry), word(entry + 0x10), word(entry + 0x18)), (3, 20, 5, 100));
        assert_eq!((sensors, word(entry + 0x28)), (&[2, 3][..], 0x15));
    }
}
