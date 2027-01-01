// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/album.rs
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


//! `caps`: pictures that programs take of themselves. Whoever shows the program keeps them.

use super::screens::Notice;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

/// Width and height of every picture.
pub const SIZE: (usize, usize) = (1280, 720);
const BYTES: usize = SIZE.0 * SIZE.1 * 4;

/// Takes the picture from whichever buffer is large enough for one.
fn take(p: &mut Process, request: &Request) -> Result<(), u32> {
    const BUFFERS: usize = 3;
    let buffers = (0..BUFFERS).map(|i| request.input(i));
    let (at, _) = buffers.into_iter().find(|b| b.1 >= BYTES as u64).ok_or(result::INVALID_SIZE)?;
    let mut pixels = vec![0; BYTES];
    p.mem.read_bytes(at, &mut pixels).map_err(|_| result::INVALID_ADDRESS)?;
    // What is behind a picture does not shine through.
    pixels.chunks_exact_mut(4).for_each(|pixel| pixel[3] = u8::MAX);
    renegadelog::info!(Service, "The program keeps a picture");
    p.tell(Notice::Picture(pixels));
    Ok(())
}

pub fn run(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        // The version of the program's library, and rules about pictures and films.
        32 | 33 | 1000 | 1001 | 1003 | 1011 | 1012 => {}
        // The number of pictures that it can look at.
        102 | 142 | 0 | 1 => reply.u64(0),
        // Where the picture is now.
        201 | 203 | 205 | 210 => {
            take(p, request)?;
            reply.bytes(&[0; 0x20]);
        }
        140 | 60002 => {
            let (at, size) = request.output(0);
            p.mem.write_bytes(at, &vec![0; size.min(0x1000) as usize]).map_err(|_| result::INVALID_ADDRESS)?;
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
