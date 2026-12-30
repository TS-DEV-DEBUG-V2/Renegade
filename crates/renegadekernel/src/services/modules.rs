// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/modules.rs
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

//! `ldr:ro`: loads parts of a program while it runs.

use super::Simple;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

const MAX_SIZE: u64 = 256 << 20;
const BAD_FILE: u32 = 22 | 4 << 9;
const BAD_ADDRESS: u32 = 22 | 1025 << 9;

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // The number of the process, which the kernel would put there, comes first.
        0 => {
            let (at, size) = (request.u64(8), request.u64(16));
            if size > MAX_SIZE {
                return Err(BAD_FILE);
            }
            let mut file = vec![0; size as usize];
            p.mem.read_bytes(at, &mut file).map_err(|_| result::INVALID_ADDRESS)?;
            let module = renegadeloader::load(&file).map_err(|_| BAD_FILE)?;
            reply.u64(p.load_module(&module));
        }
        1 => {
            let at = request.u64(8);
            let i = p.modules.iter().position(|m| m.0 == at && m.0 != crate::CODE_BASE).ok_or(BAD_ADDRESS)?;
            let (at, size) = p.modules.remove(i);
            p.mem.unmap(at, size).map_err(|_| BAD_ADDRESS)?;
        }
        // Lists of modules that belong to the program, and who asks.
        2..=4 | 10 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `ro:1` and others are the same for system software.
pub const SERVICE: Simple = Simple { name: "ldr:ro", run: root };
