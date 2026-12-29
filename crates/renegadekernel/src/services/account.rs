// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/account.rs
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

//! `acc`: the users of the console. There is one, who is always signed in locally and never online.

use super::Simple;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

/// Any number but zero, which means nobody.
pub const USER: [u8; 16] = *b"Renegade user 01";
const NAME: &[u8] = b"Renegade";
const USERS: u64 = 8;
const USER_DATA_SIZE: u64 = 0x80;
const NO_USER: u32 = 124 | 100 << 9;
const NO_IMAGE: u32 = 124 | 101 << 9;

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.u32(1),
        1 => reply.u8((request.data.get(..16) == Some(&USER)) as u8),
        2 | 3 => {
            let (at, size) = request.output(0);
            let mut list = vec![0; size.min(USERS * 16) as usize];
            if let Some(first) = list.get_mut(..16) {
                first.copy_from_slice(&USER);
            }
            p.mem.write_bytes(at, &list).map_err(|_| result::INVALID_ADDRESS)?;
        }
        4 | 51 => reply.bytes(&USER),
        5 if request.data.get(..16) == Some(&USER) => reply.service(Simple { name: "acc profile", run: profile }),
        5 => return Err(NO_USER),
        // Whether new users may be made, and whether the user cannot change.
        50 | 150 => reply.u8(0),
        101 => reply.service(Simple { name: "acc manager", run: online_account }),
        // Naming the client, in versions for different system software.
        100 | 140 | 160 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// The account that a user has online. There is none.
fn online_account(_: &mut Process, request: &Request, _: &mut Reply) -> Result<(), u32> {
    const NO_ONLINE_ACCOUNT: u32 = 124 | 200 << 9;
    match request.command {
        0..=3 | 130 | 150 => Err(NO_ONLINE_ACCOUNT),
        _ => Err(UNKNOWN_COMMAND),
    }
}

fn profile(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 | 1 => {
            if request.command == 0 {
                let (at, size) = request.output(0);
                let data = vec![0; size.min(USER_DATA_SIZE) as usize];
                p.mem.write_bytes(at, &data).map_err(|_| result::INVALID_ADDRESS)?;
            }
            reply.bytes(&USER);
            // When it was last changed.
            reply.u64(0);
            let mut name = [0; 0x20];
            name[..NAME.len()].copy_from_slice(NAME);
            reply.bytes(&name);
        }
        10 | 11 => return Err(NO_IMAGE),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
