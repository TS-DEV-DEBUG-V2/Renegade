// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/device.rs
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

//! Battery, temperature, USB, security processor and others that need little.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use super::Simple;
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

pub fn battery(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.u32(100),
        // Connected to a charger.
        1 => reply.u32(1),
        7 => reply.service(Simple { name: "psm session", run: battery_session }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn battery_session(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        1..=4 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

pub fn temperature(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const DEGREES: u32 = 40;
    match request.command {
        0 => {
            reply.u32(0);
            reply.u32(100);
        }
        1 => reply.u32(DEGREES),
        3 => reply.u32(DEGREES * 1000),
        4 => reply.service(Simple { name: "ts session", run: temperature_session }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn temperature_session(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        2 => {}
        4 => reply.u32(40f32.to_bits()),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// The host side of USB, with nothing plugged in.
pub fn usb_host(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // Naming the client, and no longer waiting for devices.
        0 | 5 => {}
        // How many devices were found.
        1..=3 => reply.u32(0),
        4 | 6 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Lights of controllers. There are none with lights.
pub fn controller_extras(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // How many controllers with lights a player has, and all players have.
        321 | 703 => reply.u64(0),
        // The buttons that belong to the system, which are never pressed.
        101 | 121 | 141 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Installed content. There is none, and Renegade does not install any.
pub fn content(_: &mut Process, request: &Request, _: &mut Reply) -> Result<(), u32> {
    const NO_STORAGE: u32 = 5 | 100 << 9;
    // Opening the storage of content (4) and the list of it (5).
    Err(if matches!(request.command, 4 | 5) { NO_STORAGE } else { UNKNOWN_COMMAND })
}

/// The security processor. It knows no settings, and there are no keys in Renegade that it could use.
pub fn security(_: &mut Process, request: &Request, _: &mut Reply) -> Result<(), u32> {
    const UNKNOWN_SETTING: u32 = 26 | 1 << 9;
    Err(if request.command == 0 { UNKNOWN_SETTING } else { UNKNOWN_COMMAND })
}

/// `csrng`: random bytes.
pub fn random(p: &mut Process, request: &Request, _: &mut Reply) -> Result<(), u32> {
    const LARGEST: u64 = 0x1_0000;
    if request.command != 0 {
        return Err(UNKNOWN_COMMAND);
    }
    // The hashes of the standard library start with numbers from the host's own source of them.
    let (at, size) = request.output(0);
    let mut bytes = Vec::new();
    while (bytes.len() as u64) < size.min(LARGEST) {
        bytes.extend(RandomState::new().build_hasher().finish().to_le_bytes());
    }
    bytes.truncate(size as usize);
    p.mem.write_bytes(at, &bytes).map_err(|_| result::INVALID_ADDRESS)
}

/// Installed programs, of which there are none.
pub fn titles(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // One interface for each kind of question.
        7988..=7999 => reply.service(Simple { name: "ns titles", run: no_titles }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn no_titles(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const NOT_FOUND: u32 = 16 | 40 << 9;
    match request.command {
        // The list of them, and events for when it changes.
        0 => reply.u32(0),
        2 | 44 | 505 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        400 => return Err(NOT_FOUND),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Events that programs use to tell each other things. Nobody else is there.
pub fn notices(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 | 1 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// The light behind the screen, which stays as it is.
pub fn backlight(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0..=2 | 4 | 6 | 7 | 9 | 10 | 12 | 13 | 15 | 17 | 18 | 24 | 26 | 27 => {}
        3 | 5 | 16 | 25 => reply.u32(1f32.to_bits()),
        8 => reply.u32(1),
        11 | 14 | 23 | 28 => reply.u8(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Clocks of the processor, the GPU and the memory. The host decides about its own.
pub fn clocks(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.service(Clock { rate: 1_020_000_000 }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

struct Clock {
    rate: u32,
}

impl Service for Clock {
    fn name(&self) -> &'static str {
        "clock"
    }

    fn call(&mut self, _: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            7 => self.rate = request.u32(0),
            8 => reply.u32(self.rate),
            9 => {}
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

/// How long programs were played, which nobody has counted. Lists are empty.
pub fn play_time(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 | 4 | 7 | 8 | 10 => reply.u32(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
