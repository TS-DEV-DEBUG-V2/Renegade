// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/hid.rs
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

//! `hid`: controllers and touch, which the guest reads from shared memory.

use renegadecpu::mem::Shared;

use super::motion::Motion;
use super::{vibration, Simple};
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::{Object, Process};

const SHARED_SIZE: u64 = 0x40000;

/// Buttons and sticks of the handheld console.
#[derive(Clone, Copy, Default, Debug)]
pub struct Controller {
    /// Bits as in `button`.
    pub buttons: u64,
    /// -32767 to 32767, right and up.
    pub left: (i32, i32),
    pub right: (i32, i32),
    /// Fingers on the screen.
    pub touches: [Option<Touch>; MAX_TOUCHES],
    pub motion: Motion,
}

pub const MAX_TOUCHES: usize = 10;
/// The size of the touchscreen, whatever the program draws.
pub const SCREEN: (u32, u32) = (1280, 720);

/// A finger on the touchscreen.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Touch {
    /// Stays the same while the finger moves.
    pub finger: u32,
    /// Inside of `SCREEN`.
    pub x: u32,
    pub y: u32,
}

pub mod button {
    pub const A: u64 = 1;
    pub const B: u64 = 1 << 1;
    pub const X: u64 = 1 << 2;
    pub const Y: u64 = 1 << 3;
    /// The sticks can be pressed as well.
    pub const LEFT_STICK: u64 = 1 << 4;
    pub const RIGHT_STICK: u64 = 1 << 5;
    pub const L: u64 = 1 << 6;
    pub const R: u64 = 1 << 7;
    pub const ZL: u64 = 1 << 8;
    pub const ZR: u64 = 1 << 9;
    pub const PLUS: u64 = 1 << 10;
    pub const MINUS: u64 = 1 << 11;
    pub const LEFT: u64 = 1 << 12;
    pub const UP: u64 = 1 << 13;
    pub const RIGHT: u64 = 1 << 14;
    pub const DOWN: u64 = 1 << 15;
}

/// The buttons that are set, for messages.
pub fn names(buttons: u64) -> String {
    let names = [
        (button::A, "A"),
        (button::B, "B"),
        (button::X, "X"),
        (button::Y, "Y"),
        (button::LEFT_STICK, "left stick"),
        (button::RIGHT_STICK, "right stick"),
        (button::L, "L"),
        (button::R, "R"),
        (button::ZL, "ZL"),
        (button::ZR, "ZR"),
        (button::PLUS, "+"),
        (button::MINUS, "-"),
        (button::LEFT, "left"),
        (button::UP, "up"),
        (button::RIGHT, "right"),
        (button::DOWN, "down"),
    ];
    names.iter().filter(|n| buttons & n.0 != 0).map(|n| n.1).collect::<Vec<_>>().join(" ")
}

impl Process {
    /// Reports the controller in shared memory, as the console does for each frame.
    pub(crate) fn update_controllers(&mut self) {
        /// The controller built into the console.
        const HANDHELD: usize = 0x9a00 + 8 * 0x5000;
        const STYLE_HANDHELD: u32 = 2;
        /// The history of handheld states follows the one for full controllers.
        const HISTORY: usize = HANDHELD + 0x28 + 0x350;
        const ENTRIES: u64 = 17;
        const ENTRY_SIZE: usize = 0x30;
        /// Connected and wired, for the console and both sides.
        const ATTRIBUTES: u32 = 0x3f;
        /// The console with both sides attached.
        const DEVICE_TYPE: u32 = 0x4;

        let Some(shared) = self.system.hid.map(|i| &self.shared[i]) else { return };
        self.system.samples += 1;
        let (sample, c) = (self.system.samples, self.system.controller);
        shared.write(HANDHELD, &STYLE_HANDHELD.to_le_bytes());
        shared.write(HANDHELD + 0x4188, &DEVICE_TYPE.to_le_bytes());
        let slot = sample % ENTRIES;
        let mut entry = Vec::with_capacity(ENTRY_SIZE);
        for v in [sample, sample, c.buttons] {
            entry.extend_from_slice(&v.to_le_bytes());
        }
        for v in [c.left.0, c.left.1, c.right.0, c.right.1, ATTRIBUTES as i32, 0] {
            entry.extend_from_slice(&v.to_le_bytes());
        }
        shared.write(HISTORY + 0x20 + slot as usize * ENTRY_SIZE, &entry);
        for (i, v) in [0, ENTRIES, slot, sample.min(ENTRIES - 1)].into_iter().enumerate() {
            shared.write(HISTORY + i * 8, &v.to_le_bytes());
        }
        /// The sensors come after the buttons, and those of handhelds after those of full controllers.
        const MOTION: usize = HANDHELD + 0x1758 + 0x708;
        self.update_motion(MOTION, sample);
        self.update_touchscreen(sample);
    }

    fn update_touchscreen(&self, sample: u64) {
        const HISTORY: usize = 0x400;
        const ENTRIES: u64 = 17;
        const FINGERS: usize = 16;
        const FINGER_SIZE: usize = 0x28;
        /// The number of the sample twice, how many fingers there are, and the fingers.
        const ENTRY_SIZE: usize = 0x18 + FINGERS * FINGER_SIZE;
        /// How wide a finger is.
        const DIAMETER: u32 = 15;
        let Some(shared) = self.system.hid.map(|i| &self.shared[i]) else { return };
        let touches: Vec<Touch> = self.system.controller.touches.iter().flatten().copied().collect();
        let slot = sample % ENTRIES;
        let mut entry = Vec::with_capacity(ENTRY_SIZE);
        for v in [sample, sample, touches.len() as u64] {
            entry.extend_from_slice(&v.to_le_bytes());
        }
        for touch in touches {
            // The time since the last sample and attributes come first.
            let x = touch.x.min(SCREEN.0 - 1);
            let y = touch.y.min(SCREEN.1 - 1);
            for v in [0, 0, 0, touch.finger, x, y, DIAMETER, DIAMETER, 0, 0] {
                entry.extend_from_slice(&v.to_le_bytes());
            }
        }
        entry.resize(ENTRY_SIZE, 0);
        shared.write(HISTORY + 0x20 + slot as usize * ENTRY_SIZE, &entry);
        for (i, v) in [0, ENTRIES, slot, sample.min(ENTRIES - 1)].into_iter().enumerate() {
            shared.write(HISTORY + i * 8, &v.to_le_bytes());
        }
    }
}

pub struct Hid;

impl Service for Hid {
    fn name(&self) -> &'static str {
        "hid"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            0 => reply.service(AppletResource),
            // Switching devices on and off, and setting how controllers are held and reported.
            1 | 11 | 21 | 26 | 31 | 32 | 41 | 51 | 66 | 67 | 69 | 70 | 72 | 74 | 76..=79 | 81 | 84 | 86 | 89 | 91 | 100
            | 102..=104 | 107 | 109 | 120 | 122..=128 | 130 | 132 | 134 | 136 | 204 | 207 | 209 | 210 | 212
            | 300..=308 | 310 | 401 | 407 | 522 | 1000 | 1002 | 1004 | 2000 | 2001 => {}
            // Whether motion is corrected, and whether controllers may vibrate and can do so.
            68 | 205 | 211 => reply.u8(1),
            // Whether the console lies still, needs new firmware or has other special settings.
            82 => reply.u8(p.is_still() as u8),
            83 | 85 | 131 | 135 | 400 | 402 | 403 | 1003 => reply.u8(0),
            // How much motion is corrected.
            71 => {
                reply.u32(0.03f32.to_bits());
                reply.u32(0.4f32.to_bits());
            }
            80 => reply.u32(1),
            309 => reply.u32(1f32.to_bits()),
            // The light of the first player, how the console is held, and how it talks to controllers.
            108 => reply.u64(1),
            129 | 208 | 1001 => reply.u64(0),
            // Splitting a pair of controllers does not make another one here.
            133 => {
                reply.u8(0);
                reply.u32(0);
            }
            201 => vibration::send(p, request)?,
            202 => vibration::actual(p, request, reply),
            206 => vibration::send_all(p, request)?,
            101 => reply.u32(0x1f),
            40 | 106 => {
                let event = p.new_event(true);
                reply.copy(event);
            }
            121 => reply.u64(0),
            // A linear resonant actuator on the left or right.
            200 => {
                reply.u32(1);
                reply.u32(1 + (request.u32(0) >> 16 & 0xff).min(1));
            }
            203 => reply.service(Simple { name: "hid vibration list", run: |_, _, _| Ok(()) }),
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

struct AppletResource;

impl Service for AppletResource {
    fn name(&self) -> &'static str {
        "hid applet resource"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        if request.command != 0 {
            return Err(UNKNOWN_COMMAND);
        }
        let index = p.system.hid.unwrap_or_else(|| {
            p.shared.push(Shared::new(SHARED_SIZE));
            p.shared.len() - 1
        });
        p.system.hid = Some(index);
        p.update_controllers();
        reply.copy(Object::Shared(index));
        Ok(())
    }
}
