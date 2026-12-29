// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/retail.rs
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

//! Services that retail programs talk to and homebrew does not: add-ons, parental control, friends, play reports.

use super::Simple;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::Process;

/// `aoc:u`: add-ons, of which there are none.
pub fn add_ons(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    /// Add-ons have the numbers after this one.
    const BASE: u64 = 0x1000;
    match request.command {
        // How many there are, and a list of them.
        2 | 3 => reply.u32(0),
        5 => reply.u64(p.program_id + BASE),
        8 | 10 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        // Add-ons that were opened, and whether that is still right.
        11 | 12 | 50 => {}
        100 | 101 => reply.service(Simple { name: "aoc purchases", run: purchases }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn purchases(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const NOTHING_BOUGHT: u32 = 166 | 400 << 9;
    match request.command {
        0 | 1 => {}
        2 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        3 | 4 => return Err(NOTHING_BOUGHT),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `ectx:aw`: details that programs add to error reports. Nobody reads them here.
pub fn error_context(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.service(Simple { name: "ectx registrar", run: error_registrar }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn error_registrar(_: &mut Process, request: &Request, _: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => Ok(()),
        _ => Err(UNKNOWN_COMMAND),
    }
}

/// `pctl`: parental control, which is off.
pub fn parental_control(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 | 1 => reply.service(Simple { name: "pctl service", run: parental_service }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn parental_service(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // Starting it, and asking whether something is allowed. It is.
        1 | 1001 | 1002 | 1004 | 1005 | 1013 | 1014 | 1016 | 1061 | 1063 | 1064 => {}
        // Whether there are restrictions.
        1003 | 1006 | 1031 | 1062 | 1065 => reply.u8(0),
        // Whether talking to others is possible.
        1017 | 1018 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `mm:u`: how fast the parts of the console run. They run as fast as they can.
pub fn speeds(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0..=2 | 5 | 6 => {}
        3 | 7 => reply.u32(0),
        // The number of the request.
        4 => reply.u32(1),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `prepo`: reports for the maker of a program about how it is used. They are not sent to anyone.
pub fn play_reports(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        10100..=10107 | 10200 | 20100 | 20101 => {}
        10300 => reply.u32(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `friend`: friends, of which there are none.
pub fn friends(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.service(Simple { name: "friend service", run: friend_service }),
        1 => reply.service(Simple { name: "friend notifications", run: friend_notifications }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn friend_service(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        // The lists of friends and blocked people, and then what the program says about itself.
        10100 | 10101 | 10400 => reply.u32(0),
        10600 | 10601 | 10610 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn friend_notifications(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const NOTHING_NEW: u32 = 121 | 15 << 9;
    match request.command {
        0 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        1 => {}
        2 => return Err(NOTHING_NEW),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
