// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/attached.rs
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

//! `hidbus`: what can be attached to the rail of a controller, such as a ring to pull at. Nothing is.

use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::Process;

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    /// There is no such device, as module 218 says it.
    const NOT_ATTACHED: u32 = 218 | 3 << 9;
    match request.command {
        // The bus of a controller, and whether it has one.
        1 => reply.bytes(&[0; 0x10]),
        // Whether something is attached.
        3 => reply.u8(0),
        5 | 6 | 13 | 14 | 16 => {}
        11 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        7 | 8 | 9 | 10 | 15 => return Err(NOT_ATTACHED),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
