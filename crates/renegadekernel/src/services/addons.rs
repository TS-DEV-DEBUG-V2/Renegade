// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/addons.rs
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

//! `aoc:u`: add-ons that were bought for a title. The frontend gives them to the kernel, and they are opened as storages.

use super::retail::purchases;
use super::Simple;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

/// Add-ons have the numbers after this one.
const BASE: u64 = 0x1000;

fn base(p: &Process) -> u64 {
    p.program_id + BASE
}

/// The numbers that the program knows them by.
fn numbers(p: &Process) -> Vec<u32> {
    const MOST: u64 = 0x1000;
    let base = base(p);
    p.system.add_ons.range(base..base + MOST).map(|(id, _)| (id - base) as u32).collect()
}

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        2 => reply.u32(numbers(p).len() as u32),
        3 => {
            let (at, size) = request.output(0);
            let (first, most) = (request.u32(0) as usize, (request.u32(4) as usize).min(size as usize / 4));
            let some: Vec<u32> = numbers(p).into_iter().skip(first).take(most).collect();
            let bytes: Vec<u8> = some.iter().flat_map(|n| n.to_le_bytes()).collect();
            p.mem.write_bytes(at, &bytes).map_err(|_| result::INVALID_ADDRESS)?;
            reply.u32(some.len() as u32);
        }
        5 => reply.u64(base(p)),
        // They are always ready.
        7 => {}
        8 | 10 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        // Add-ons that were opened, and whether that is still right.
        9 | 11 | 12 | 50 => {}
        100 | 101 => reply.service(Simple { name: "aoc purchases", run: purchases }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
