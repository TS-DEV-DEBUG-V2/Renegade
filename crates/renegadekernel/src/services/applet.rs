// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/applet.rs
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

//! `appletOE`: the life of an application on screen.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use super::{library, Simple};
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{End, Object, Process};

const NO_LAUNCH_PARAMETER: u32 = 128 | 2 << 9;
const NOT_SUPPORTED: u32 = 128 | 509 << 9;
const NO_MESSAGES: u32 = 128 | 3 << 9;
const FOCUS_CHANGED: u32 = 15;
const IN_FOCUS: u8 = 1;
const LAYER: u64 = 1;
const SAVE_SIZE: u64 = 64 << 20;
const RESOURCE_USER_ID: u64 = 1;

pub fn entry(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.service(Simple { name: "applet proxy", run: proxy }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

pub fn proxy(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            // The program waits for the message that gives it the focus.
            let event = p.new_event(true);
            p.system.dock.hear(event);
            reply.service(CommonState { event, messages: VecDeque::from([FOCUS_CHANGED]) });
        }
        1 => reply.service(Simple { name: "applet self controller", run: self_controller }),
        2 => reply.service(Simple { name: "applet window controller", run: window_controller }),
        3 => reply.service(Simple { name: "applet audio controller", run: audio_controller }),
        4 => reply.service(Simple { name: "applet display controller", run: nothing }),
        10 => reply.service(Simple { name: "applet winding controller", run: nothing }),
        11 => reply.service(Simple { name: "applet library creator", run: library::creator }),
        20 => reply.service(Simple { name: "application functions", run: application_functions }),
        1000 => reply.service(Simple { name: "applet debug functions", run: nothing }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn nothing(_: &mut Process, _: &Request, _: &mut Reply) -> Result<(), u32> {
    Err(UNKNOWN_COMMAND)
}

/// Bytes that programs and applets hand to each other.
pub struct Parcel {
    pub data: Rc<RefCell<Vec<u8>>>,
    /// Whether this is the interface for reading it, and not the one for opening it.
    pub is_open: bool,
}

impl Service for Parcel {
    fn name(&self) -> &'static str {
        if self.is_open { "applet storage accessor" } else { "applet storage" }
    }

    fn parcel(&self) -> Option<Rc<RefCell<Vec<u8>>>> {
        Some(self.data.clone())
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        const OUT_OF_BOUNDS: u32 = 128 | 503 << 9;
        let mut data = self.data.borrow_mut();
        let start = request.u64(0) as usize;
        match request.command {
            0 if !self.is_open => reply.service(Parcel { data: self.data.clone(), is_open: true }),
            0 => reply.u64(data.len() as u64),
            10 if self.is_open => {
                let (at, size) = request.input(0);
                let part = data.get_mut(start..).and_then(|d| d.get_mut(..size as usize)).ok_or(OUT_OF_BOUNDS)?;
                p.mem.read_bytes(at, part).map_err(|_| result::INVALID_ADDRESS)?;
            }
            11 if self.is_open => {
                let (at, size) = request.output(0);
                let part = data.get(start..).and_then(|d| d.get(..size as usize)).ok_or(OUT_OF_BOUNDS)?;
                p.mem.write_bytes(at, part).map_err(|_| result::INVALID_ADDRESS)?;
            }
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

struct CommonState {
    event: Object,
    messages: VecDeque<u32>,
}

impl Service for CommonState {
    fn name(&self) -> &'static str {
        "applet common state"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            0 => reply.copy(self.event),
            1 => {
                let message = self.messages.pop_front().or_else(|| p.system.dock.message());
                if let Object::Event(i) = self.event {
                    p.events[i] = !self.messages.is_empty() || p.system.dock.has_message();
                }
                reply.u32(message.ok_or(NO_MESSAGES)?);
            }
            5 => reply.u8(p.system.dock.is_docked as u8),
            6 => reply.u32(p.system.dock.is_docked as u32),
            9 => reply.u8(IN_FOCUS),
            // Virtual reality, the backlight and boosting the processor.
            50 | 55 => reply.u8(0),
            // The last one is about what happens when another program is started.
            3 | 4 | 10 | 11 | 20 | 32 | 51..=54 | 59 | 64..=67 | 80 | 90 | 900 => {}
            // The dock, the kind of display and its copy protection, and the region.
            40 | 62 | 68 | 91 | 200 | 300 => reply.u32(0),
            // The console never goes to sleep, so holding it awake always works.
            13 => {
                let event = p.new_event(true);
                reply.copy(event);
            }
            60 => {
                let (width, height) = p.system.dock.size();
                reply.u32(width);
                reply.u32(height);
            }
            61 => {
                let event = p.new_event(false);
                p.system.dock.hear_size(event);
                reply.copy(event);
            }
            14 | 63 => {
                let event = p.new_event(false);
                reply.copy(event);
            }
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

fn self_controller(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => p.end = Some(End::Exited),
        // Preferences about exiting, notifications, focus, screenshots and dimming.
        1..=4 | 10..=20 | 46 | 50 | 51 | 60..=62 | 64 | 65 | 68 | 70 | 72 | 80 | 100 | 110 | 120 | 130 => {}
        // Whether it is dark, and whether the console can tell.
        63 | 66 | 71 => reply.u32(0),
        67 | 69 => reply.u8(0),
        21 => reply.u64(p.program_id),
        41 => return Err(NOT_SUPPORTED),
        9 => {
            let event = p.new_event(true);
            reply.copy(event);
        }
        40 => reply.u64(LAYER),
        // The second layer is for recording, which nobody does.
        44 => {
            reply.u64(LAYER);
            reply.u64(0);
        }
        91 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        90 => reply.u64(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn window_controller(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        1 | 2 => reply.u64(RESOURCE_USER_ID),
        10..=12 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn audio_controller(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 | 3 | 4 => {}
        1 | 2 => reply.u32(1f32.to_bits()),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn application_functions(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        1 => {
            const USER_WHO_STARTED: u32 = 2;
            if request.u32(0) != USER_WHO_STARTED || std::mem::replace(&mut p.system.user_told, true) {
                return Err(NO_LAUNCH_PARAMETER);
            }
            const MAGIC: u32 = 0xc794_97ca;
            const SIZE: usize = 0x88;
            let mut data = [&MAGIC.to_le_bytes()[..], &[1, 0, 0, 0], &p.system.users.playing().id].concat();
            data.resize(SIZE, 0);
            reply.service(Parcel { data: Rc::new(RefCell::new(data)), is_open: false });
        }
        // Making room for what the program saves, and how much there is.
        20 | 25 => reply.u64(0),
        26 => {
            reply.u64(SAVE_SIZE);
            reply.u64(SAVE_SIZE);
        }
        21 => reply.bytes(&super::region::language()),
        22 => renegadelog::info!(Service, "The program would end with result {:#x}", request.u32(0)),
        // Rules for the home button, recording, crashes, copyright notices and what to tell the next program.
        30..=33 | 60 | 66..=68 | 90 | 100..=102 | 121 | 122 | 124 | 131 | 170 | 181 | 190 => {}
        23 => reply.bytes(b"1.0.0\0\0\0\0\0\0\0\0\0\0\0"),
        27 => {
            // Where the cache is, and how much room is missing for it.
            reply.u32(1);
            reply.u64(0);
        }
        28 => {
            reply.u64(SAVE_SIZE);
            reply.u64(SAVE_SIZE);
        }
        29 => {
            reply.u32(8);
            reply.u64(SAVE_SIZE);
        }
        // A number for this console and the maker of the program.
        50 => reply.bytes(b"Renegade console"),
        65 => reply.u8(0),
        70..=72 | 80 => p.end = Some(End::Exited),
        // Play statistics, the version that is needed, and how the program ended the last time.
        110 | 111 | 180 | 200 => reply.u32(0),
        // Nobody sent an invitation or a notification.
        141 | 151 => return Err(NO_LAUNCH_PARAMETER),
        40 => reply.u8(1),
        // Which part of a title with several programs ran before this one: none.
        123 => reply.u32(u32::MAX),
        // Events for GPU errors, invitations, notifications and the health warning.
        130 | 140 | 150 | 160 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
