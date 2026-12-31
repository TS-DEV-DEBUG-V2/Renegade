// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/wordlist.rs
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

//! `ngc:u`: the newer way to look for bad words. Renegade has no list of them, so every text is fine as it is.

use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

/// Texts are names and messages.
const MOST: u64 = 0x1_0000;
/// No kind of bad word was found.
const NOTHING: u32 = 0;

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // The version of the list.
        0 => reply.u32(1),
        // Which kinds of bad words are in a text.
        1 => reply.u32(NOTHING),
        // The same, with the text without them.
        2 => {
            let ((from, size), (to, room)) = (request.input(0), request.output(0));
            let mut text = vec![0; size.min(room).min(MOST) as usize];
            p.mem.read_bytes(from, &mut text).map_err(|_| result::INVALID_ADDRESS)?;
            p.mem.write_bytes(to, &text).map_err(|_| result::INVALID_ADDRESS)?;
            reply.u32(NOTHING);
        }
        // Loads the list anew.
        3 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
