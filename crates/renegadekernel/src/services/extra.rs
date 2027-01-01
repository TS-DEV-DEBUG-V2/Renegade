// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/extra.rs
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

//! Services for parts of the console that Renegade does not have, such as cameras, figures and nearby consoles. They
//! answer as if the part was there and nobody used it.

use renegadecpu::mem::Shared;

use super::account::Asynchronous;
use super::Simple;
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{Object, Process};

type Answer = Result<(), u32>;

fn event(p: &mut Process, reply: &mut Reply, signaled: bool) {
    let event = p.new_event(signaled);
    reply.copy(event);
}

/// Fills a buffer of the program with zeros.
fn blank(p: &mut Process, (at, size): (u64, u64), most: u64) -> Answer {
    p.mem.write_bytes(at, &vec![0; size.min(most) as usize]).map_err(|_| result::INVALID_ADDRESS)
}

/// `ssl`: encrypted connections. Everything about them can be set up, but no server is ever trusted.
pub fn encryption(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 | 100 => reply.service(Simple { name: "ssl context", run: encryption_context }),
        1 | 3 | 7 => reply.u32(0),
        // The certificates that the console trusts: none.
        2 => {
            blank(p, request.output(0), 0x1_0000)?;
            reply.u32(0);
        }
        4..=6 | 8 | 9 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn encryption_context(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 | 6 | 7 | 9 | 10 | 11 => {}
        1 | 3 => reply.u32(0),
        2 | 100 => reply.service(Simple { name: "ssl connection", run: encrypted_connection }),
        4 | 5 | 8 | 12 => reply.u64(1),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn encrypted_connection(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    const NOT_CONNECTED: u32 = 123 | 206 << 9;
    match request.command {
        0 => reply.u32(u32::MAX),
        1..=3 | 17 | 19 | 21 | 22 | 25 => {}
        4 | 5 | 6 | 7 | 14 | 16 | 18 | 20 | 23 => reply.u32(0),
        8..=13 | 15 => return Err(NOT_CONNECTED),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `audin:u`: microphones, of which there are none.
pub fn microphones(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    const NO_DEVICE: u32 = 153 | 1 << 9;
    match request.command {
        0 | 2 | 4 => reply.u32(0),
        1 | 3 => return Err(NO_DEVICE),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

const NO_READER: u32 = 115 | 64 << 9;

/// `nfp:user`: figures that are held to the console. It has no reader for them.
pub fn figures(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple { name: "figure reader", run: figure_reader }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn figure_reader(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 | 1 | 400 | 401 => {}
        // No devices.
        2 | 404 => return Err(NO_READER),
        17 | 18 | 23 | 407 => event(p, reply, false),
        // Started, with nothing to read.
        19 | 402 => reply.u32(1),
        3..=16 | 20..=22 | 24 | 405 | 406 | 408.. => return Err(NO_READER),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `nfc:user`: the same reader for other things.
pub fn tags(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple { name: "tag reader", run: tag_reader }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn tag_reader(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 | 1 | 400 | 401 => {}
        2 | 402 => reply.u32(1),
        // Whether it is switched on.
        3 | 403 => reply.u8(0),
        407 => event(p, reply, false),
        404..=1500 => return Err(NO_READER),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `irs`: the camera in the right controller, which never sees anything.
pub fn infrared(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        302 | 303 | 305..=310 | 312..=319 => {}
        304 => {
            p.shared.push(Shared::new(0x8000));
            reply.copy(Object::Shared(p.shared.len() - 1));
        }
        311 => reply.u32(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `ldn:u`: other consoles nearby. There are none.
pub fn nearby(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 | 1 => {
            let changed = p.new_event(false);
            reply.service(Nearby { state: 0, changed });
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

struct Nearby {
    state: u32,
    changed: Object,
}

impl Service for Nearby {
    fn name(&self) -> &'static str {
        "ldn communication"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
        const BAD_STATE: u32 = 203 | 32 << 9;
        const NOT_FOUND: u32 = 203 | 64 << 9;
        const NONE: u32 = 0;
        const READY: u32 = 1;
        const HOST_OPEN: u32 = 2;
        const GUEST_OPEN: u32 = 4;
        let state = match request.command {
            0 => {
                reply.u32(self.state);
                return Ok(());
            }
            3 => {
                reply.u32(0);
                return Ok(());
            }
            100 => {
                reply.copy(self.changed);
                return Ok(());
            }
            // What is there to see.
            102 | 103 => {
                reply.u32(0);
                return Ok(());
            }
            1 | 2 | 4 | 5 | 101 => return Err(BAD_STATE),
            200 => HOST_OPEN,
            201 | 301 => READY,
            300 => GUEST_OPEN,
            202 | 203 | 302 | 303 => return Err(NOT_FOUND),
            204..=209 | 304 => return Ok(()),
            400 | 402 => READY,
            401 => NONE,
            _ => return Err(UNKNOWN_COMMAND),
        };
        if self.state != state {
            self.state = state;
            if let Object::Event(i) = self.changed {
                p.events[i] = true;
                p.notify(self.changed);
            }
        }
        Ok(())
    }
}

/// `bcat`: news and other files that a program gets now and then. Nothing ever comes.
pub fn deliveries(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple { name: "bcat service", run: delivery_service }),
        1 | 2 => reply.service(Simple { name: "bcat storage", run: delivery_storage }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn delivery_service(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        10100 | 10101 => reply.service(Simple { name: "bcat progress", run: delivery_progress }),
        10200 | 20100 | 20101 | 20300 | 20301 | 30100 | 30101 | 30200 | 30201 | 30202 | 30203 | 30300 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn delivery_progress(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => event(p, reply, true),
        1 => {
            const DONE: u8 = 9;
            let (at, size) = request.output(0);
            let mut progress = vec![0; size.min(0x200) as usize];
            if let Some(state) = progress.first_mut() {
                *state = DONE;
            }
            p.mem.write_bytes(at, &progress).map_err(|_| result::INVALID_ADDRESS)?;
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn delivery_storage(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    fn nothing(_: &mut Process, _: &Request, _: &mut Reply) -> Answer {
        const NOT_FOUND: u32 = 122 | 2 << 9;
        Err(NOT_FOUND)
    }
    match request.command {
        0 => reply.service(Simple { name: "bcat file", run: nothing }),
        1 => reply.service(Simple { name: "bcat folder", run: nothing }),
        10 => reply.u32(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `nsd`: which servers belong to this console. Names stay as they are.
pub fn server_names(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        10..=14 => {
            const SIZE: u64 = 0x100;
            let ((from, size), (to, room)) = (request.input(0), request.output(0));
            let mut name = vec![0; size.min(room).min(SIZE) as usize];
            p.mem.read_bytes(from, &mut name).map_err(|_| result::INVALID_ADDRESS)?;
            name.resize(room.min(SIZE) as usize, 0);
            p.mem.write_bytes(to, &name).map_err(|_| result::INVALID_ADDRESS)?;
        }
        20 | 21 => {
            // Two times, one as a result and one in a buffer.
            let mut text = b"lp1".to_vec();
            text.resize(request.output(0).1.min(8) as usize, 0);
            p.mem.write_bytes(request.output(0).0, &text).map_err(|_| result::INVALID_ADDRESS)?;
        }
        50 | 60 | 61 | 62 => {}
        100 => reply.u32(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `caps`: screenshots that programs take, which are not kept.
pub fn screenshots(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        // The version of the program's library, and rules about pictures and films.
        32 | 33 | 1000 | 1001 | 1003 | 1011 | 1012 => {}
        // The number of pictures.
        102 | 142 | 0 | 1 => reply.u64(0),
        // Where the picture is now.
        201 | 203 | 205 | 210 => reply.bytes(&[0; 0x20]),
        140 | 60002 => {
            blank(p, request.output(0), 0x1000)?;
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `mii`: the figures that users make of themselves. There is one that everybody starts with.
pub fn miis(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple { name: "mii database", run: mii_database }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn default_mii() -> [u8; 0x58] {
    let mut mii = [0; 0x58];
    mii[..0x10].copy_from_slice(b"Renegade Mii 001");
    for (at, letter) in "Renegade".encode_utf16().enumerate() {
        mii[0x10 + at * 2..][..2].copy_from_slice(&letter.to_le_bytes());
    }
    // Height, build, hair, eyes, eyebrows, nose, mouth, beard, glasses and a mole.
    for (at, value) in [
        (0x29, 64), (0x2a, 64), (0x31, 33), (0x34, 2), (0x36, 4), (0x37, 3), (0x38, 4), (0x39, 2), (0x3a, 12), (0x3b, 6),
        (0x3d, 4), (0x3e, 3), (0x3f, 6), (0x40, 2), (0x41, 10), (0x42, 1), (0x43, 4), (0x44, 9), (0x45, 23), (0x47, 4),
        (0x48, 3), (0x49, 13), (0x4d, 4), (0x4e, 10), (0x51, 4), (0x52, 10), (0x54, 4), (0x55, 2), (0x56, 20),
    ] {
        mii[at] = value;
    }
    mii
}

fn mii_database(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    const NOT_FOUND: u32 = 126 | 4 << 9;
    match request.command {
        // Whether it changed, is full or is damaged, and how many there are. The user made none.
        0 | 1 | 20 => reply.u8(0),
        2..=4 | 8 | 9 => reply.u32(0),
        5 | 10 | 21 | 24 | 25 => return Err(NOT_FOUND),
        6 | 7 => reply.bytes(&default_mii()),
        11..=19 | 22 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    let _ = p;
    Ok(())
}

/// `fatal`: the last thing a program does when it cannot go on.
pub fn fatal(p: &mut Process, request: &Request, _: &mut Reply) -> Answer {
    match request.command {
        0..=2 => {
            let code = request.u32(0);
            renegadelog::error!(Service, "The program gives up: {:04}-{:04} ({code:#x})", 2000 + (code & 0x1ff), code >> 9);
            let pc = p.threads[p.current].cpu.guest_pc();
            p.end = Some(crate::End::Aborted { reason: code as u64, pc });
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `npns`, `nim` and others that wait for something from the network.
pub fn notifications(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    const NOT_CONNECTED: u32 = 137 | 2 << 9;
    match request.command {
        1 | 2 | 3 | 4 | 21 | 22 | 23 | 25 | 31 => {}
        5 | 7 | 8 => event(p, reply, false),
        _ => return Err(NOT_CONNECTED),
    }
    Ok(())
}

/// `nim:eca`: the shop.
pub fn shop(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    const NO_SHOP: u32 = 137 | 2 << 9;
    match request.command {
        0 => reply.service(Simple { name: "shop service", run: |_, _, _| Err(NO_SHOP) }),
        1 | 2 | 4 | 5 => {
            let event = p.new_event(true);
            reply.service(Asynchronous { event, code: NO_SHOP });
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `ntc`: asks a server for the time. The clock of the host is right already.
pub fn network_time(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => {
            let event = p.new_event(true);
            reply.service(Asynchronous { event, code: 0 });
        }
        100 | 101 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Reports of errors and other notes for system software, which nobody reads.
pub fn ignored(_: &mut Process, _: &Request, _: &mut Reply) -> Answer {
    Ok(())
}
