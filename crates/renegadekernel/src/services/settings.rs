// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/settings.rs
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

//! `set`, `set:sys` and `apm`.

use super::region::{self, LANGUAGES};
use super::{Simple, FIRMWARE};
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

/// Older programs only have room for the first ones.
const OLD: usize = 15;

pub fn settings(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.bytes(&region::language()),
        1 | 5 => {
            let (at, size) = request.output(0);
            let all = if request.command == 1 { OLD } else { LANGUAGES.len() };
            let count = all.min(size as usize / 8);
            let codes: Vec<u8> = (0..count).flat_map(region::code).collect();
            p.mem.write_bytes(at, &codes).map_err(|_| result::INVALID_ADDRESS)?;
            reply.u32(count as u32);
        }
        2 => reply.bytes(&region::code(request.u32(0) as usize)),
        3 => reply.u32(OLD as u32),
        6 => reply.u32(LANGUAGES.len() as u32),
        4 => reply.u32(region::region()),
        // The letters on a real keyboard, which has none here.
        7 | 9 => {
            let (at, size) = request.output(0);
            p.mem.write_bytes(at, &vec![0; size.min(0x1000) as usize]).map_err(|_| result::INVALID_ADDRESS)?;
        }
        // Whether the console is one in a shop.
        8 => reply.u8(0),
        11 => {
            let (at, size) = request.output(0);
            let mut name = b"Renegade".to_vec();
            name.resize(size.min(0x80) as usize, 0);
            p.mem.write_bytes(at, &name).map_err(|_| result::INVALID_ADDRESS)?;
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

pub fn system(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        3 | 4 => {
            let mut info = [0; 0x100];
            info[..3].copy_from_slice(&FIRMWARE);
            let [major, minor, micro] = FIRMWARE;
            let version = format!("{major}.{minor}.{micro}");
            for (at, text) in [(0x8, "NX"), (0x68, version.as_str()), (0x80, version.as_str())] {
                info[at..at + text.len()].copy_from_slice(text.as_bytes());
            }
            p.mem.write_bytes(request.output(0).0, &info).map_err(|_| result::INVALID_ADDRESS)?;
        }
        // The light theme.
        23 => reply.u32(0),
        // The console's number for Miis that are made on it. All of ours have 0.
        90 => reply.bytes(&[0; 16]),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

pub fn performance(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.service(Simple { name: "apm session", run: performance_session }),
        1 => reply.u32(p.system.dock.is_docked as u32),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn performance_session(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {}
        1 => reply.u32(p.system.dock.speeds()),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
