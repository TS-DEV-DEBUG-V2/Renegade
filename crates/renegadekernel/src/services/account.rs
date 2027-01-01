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

//! `acc`: the users of the console. They are always signed in locally and never online.

use super::screens::Notice;
use super::users::{User, MOST};
use super::Simple;
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{Object, Process};

const USER_DATA_SIZE: u64 = 0x80;
const NO_ONLINE_ACCOUNT: u32 = 124 | 200 << 9;
const NO_USER: u32 = 124 | 100 << 9;
const NO_IMAGE: u32 = 124 | 101 << 9;

/// Consoles tell for whom a program was opened, once for each time that somebody else plays.
fn opened(p: &mut Process, id: Option<&[u8]>) {
    let Some(user) = p.system.users.find(id).cloned() else { return };
    if p.system.screens.playing.replace(user.id) != Some(user.id) {
        p.tell(Notice::Playing { name: user.name, picture: user.picture });
    }
}

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.u32(p.system.users.all().len() as u32),
        1 => reply.u8(p.system.users.find(request.data.get(..16)).is_some() as u8),
        // All, those who can be chosen, and those who may use this program.
        2 | 3 | 141 => {
            let (at, size) = request.output(0);
            let mut list = vec![0; size.min(MOST as u64 * 16) as usize];
            for (to, user) in list.chunks_exact_mut(16).zip(p.system.users.all()) {
                to.copy_from_slice(&user.id);
            }
            p.mem.write_bytes(at, &list).map_err(|_| result::INVALID_ADDRESS)?;
        }
        4 | 6 | 51 => reply.bytes(&p.system.users.playing().id),
        5 => reply.service(Profile { user: p.system.users.find(request.data.get(..16)).ok_or(NO_USER)?.clone() }),
        // Users of whom the program kept something open.
        60 | 131 => {
            let (at, size) = request.output(0);
            p.mem.write_bytes(at, &vec![0; size.min(MOST as u64 * 16) as usize]).map_err(|_| result::INVALID_ADDRESS)?;
        }
        99 | 110 | 111 => {}
        102 | 103 => {
            opened(p, request.data.get(..16));
            let event = p.new_event(true);
            reply.service(Asynchronous { event, code: NO_ONLINE_ACCOUNT });
        }
        130 => reply.service(Simple { name: "acc manager", run: online_account }),
        // Whether new users may be made, and whether the user cannot change.
        50 | 150 => reply.u8(0),
        101 => {
            opened(p, request.data.get(..16));
            reply.service(Simple { name: "acc manager", run: online_account });
        }
        // Naming the client, in versions for different system software.
        100 | 140 | 160 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// The account that a user has online. There is none.
fn online_account(_: &mut Process, request: &Request, _: &mut Reply) -> Result<(), u32> {
    match request.command {
        160 => Ok(()),
        0..=3 | 130 | 150 | 170 => Err(NO_ONLINE_ACCOUNT),
        _ => Err(UNKNOWN_COMMAND),
    }
}

/// Something that would go on in the background, and is done already.
pub struct Asynchronous {
    pub event: Object,
    pub code: u32,
}

impl Service for Asynchronous {
    fn name(&self) -> &'static str {
        "asynchronous call"
    }

    fn call(&mut self, _: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            0 => reply.copy(self.event),
            1 => {}
            2 => reply.u8(1),
            3 if self.code != 0 => return Err(self.code),
            3 => {}
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

struct Profile {
    user: User,
}

impl Service for Profile {
    fn name(&self) -> &'static str {
        "acc profile"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        let picture = &self.user.picture;
        match request.command {
            0 | 1 => {
                if request.command == 0 {
                    let (at, size) = request.output(0);
                    let data = vec![0; size.min(USER_DATA_SIZE) as usize];
                    p.mem.write_bytes(at, &data).map_err(|_| result::INVALID_ADDRESS)?;
                }
                reply.bytes(&self.user.id);
                // When it was last changed.
                reply.u64(0);
                reply.bytes(&self.user.name_bytes());
            }
            10 | 11 if picture.is_empty() => return Err(NO_IMAGE),
            10 => reply.u32(picture.len() as u32),
            11 => {
                let (at, size) = request.output(0);
                let part = &picture[..picture.len().min(size as usize)];
                p.mem.write_bytes(at, part).map_err(|_| result::INVALID_ADDRESS)?;
                reply.u32(picture.len() as u32);
            }
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}
