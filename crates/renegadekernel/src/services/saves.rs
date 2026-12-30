// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/saves.rs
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

//! Lists of what the program saved, for itself, for its users and as caches. Other programs are not shown.

use std::path::PathBuf;

use super::fs::{beside, CACHE, DEVICE};
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

const ENTRY: usize = 0x60;
const USER: u8 = 1;

pub struct List {
    entries: Vec<[u8; ENTRY]>,
}

fn size_of(folder: &PathBuf) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| if e.path().is_dir() { size_of(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
}

impl List {
    pub fn new(p: &Process) -> List {
        const MOST_CACHES: u16 = 32;
        let Some(folder) = p.system.saves.clone() else { return List { entries: Vec::new() } };
        let users = p.system.users.all().iter().map(|u| (USER, u.id, 0, p.system.users.saves(&folder, Some(&u.id))));
        let device = [(DEVICE, [0; 16], 0, beside(folder.clone(), "device"))];
        let caches = (0..MOST_CACHES).map(|i| (CACHE, [0; 16], i, beside(folder.clone(), &format!("cache {i}"))));
        let all = users.chain(device).chain(caches).filter(|(.., folder)| folder.is_dir());
        let entries = all.enumerate().map(|(i, (kind, user, index, folder))| {
            const FIRST: u64 = 0x1000;
            const IN_CONSOLE: u8 = 1;
            let mut entry = [0; ENTRY];
            entry[..8].copy_from_slice(&(FIRST + i as u64).to_le_bytes());
            entry[8..10].copy_from_slice(&[IN_CONSOLE, kind]);
            entry[0x10..0x20].copy_from_slice(&user);
            entry[0x28..0x30].copy_from_slice(&p.program_id.to_le_bytes());
            entry[0x30..0x38].copy_from_slice(&size_of(&folder).to_le_bytes());
            entry[0x38..0x3a].copy_from_slice(&index.to_le_bytes());
            entry
        });
        List { entries: entries.collect() }
    }

    /// Only those of one kind.
    pub fn only(mut self, kind: u8) -> List {
        self.entries.retain(|e| e[9] == kind);
        self
    }
}

impl Service for List {
    fn name(&self) -> &'static str {
        "save data list"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        if request.command != 0 {
            return Err(UNKNOWN_COMMAND);
        }
        let (at, size) = request.output(0);
        let count = self.entries.len().min(size as usize / ENTRY);
        let some: Vec<u8> = self.entries.drain(..count).flatten().collect();
        p.mem.write_bytes(at, &some).map_err(|_| result::INVALID_ADDRESS)?;
        reply.u64(count as u64);
        Ok(())
    }
}
