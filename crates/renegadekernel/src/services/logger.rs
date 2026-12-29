// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/logger.rs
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

//! `lm`: what retail programs tell the system's log.

use super::Simple;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::Process;

pub fn root(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.service(Simple { name: "lm logger", run: logger }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn logger(p: &mut Process, request: &Request, _: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            const LARGEST: u64 = 0x1_0000;
            let (at, size) = request.input(0);
            let mut packet = vec![0; size.min(LARGEST) as usize];
            if p.mem.read_bytes(at, &mut packet).is_ok() {
                if let Some(text) = text(&packet) {
                    renegadelog::info!(Guest, "{}", text.trim_end());
                }
            }
        }
        // Where the log goes.
        1 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// The message of a packet: a header, then fields with a key and a size each.
fn text(packet: &[u8]) -> Option<String> {
    const HEADER: usize = 0x18;
    const TEXT: u64 = 2;
    let mut rest = packet.get(HEADER..)?;
    let mut found = String::new();
    while !rest.is_empty() {
        let Some((key, after)) = number(rest) else { break };
        let Some((size, after)) = number(after) else { break };
        let size = (size as usize).min(after.len());
        if key == TEXT {
            found.push_str(&String::from_utf8_lossy(&after[..size]));
        }
        rest = &after[size..];
    }
    let found = found.trim_matches('\0');
    (!found.trim().is_empty()).then(|| found.to_string())
}

/// A number in groups of 7 bits, and what follows it.
fn number(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0;
    for (i, &byte) in bytes.iter().enumerate().take(9) {
        value |= (byte as u64 & 0x7f) << (i * 7);
        if byte & 0x80 == 0 {
            return Some((value, &bytes[i + 1..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn packets_have_their_text() {
        let mut packet = vec![0; 0x18];
        packet.extend([3, 1, 77, 2, 5]);
        packet.extend(b"hello");
        assert_eq!(super::text(&packet).as_deref(), Some("hello"));
        // A size past the end, and one that never ends.
        packet[0x1c] = 100;
        assert_eq!(super::text(&packet).as_deref(), Some("hello"));
        assert_eq!(super::text(&[0xff; 0x40]), None);
    }
}
