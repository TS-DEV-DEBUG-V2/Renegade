// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/system.rs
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

//! Services that belong to the system more than to games, and which some programs still ask for something: chats, alarms,
//! background work, wireless controllers and what the console was made with.

use super::Simple;
use crate::ipc::{Reply, Request, ServiceRef, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

type Answer = Result<(), u32>;
type Run = fn(&mut Process, &Request, &mut Reply) -> Answer;

/// The service with this name, if it is one of these.
pub fn find(name: &str) -> Option<ServiceRef> {
    let (name, run): (&'static str, Run) = match name {
        "ngct:u" | "ngct:s" => ("ngct", word_check),
        "notif:a" | "notif:s" => ("notif", alarms),
        "bgtc:t" | "bgtc:sc" => ("bgtc", background_work),
        "btm:u" => ("btm", bluetooth),
        "bt" => ("bt", bluetooth_low_energy),
        "audctl" => ("audctl", audio_control),
        "audrec:u" => ("audrec", recorders),
        "set:cal" => ("set:cal", made_with),
        "set:fd" => ("set:fd", accepted),
        "apm:sys" => ("apm:sys", performance),
        "pcv" | "pcv:imm" => ("pcv", accepted),
        "fgm" | "fgm:sys" => ("fgm", speed_requests),
        "arp:r" => ("arp", launch_details),
        "olsc:u" => ("olsc", online_saves),
        "mnpp:app" => ("mnpp", accepted),
        "hid:dbg" => ("hid:dbg", accepted),
        "psc:m" => ("psc", power_states),
        "pgl" => ("pgl", accepted),
        _ => return None,
    };
    Some(std::rc::Rc::new(std::cell::RefCell::new(Simple { name, run })))
}

fn event(p: &mut Process, reply: &mut Reply, signaled: bool) {
    let event = p.new_event(signaled);
    reply.copy(event);
}

/// Everything is taken, and nothing comes of it.
fn accepted(_: &mut Process, _: &Request, _: &mut Reply) -> Answer {
    Ok(())
}

/// `ngct`: looks for words that others should not see. The list of them belongs to the system, so none are found.
fn word_check(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    /// Longer than any text that is checked.
    const MOST: u64 = 0x1_0000;
    match request.command {
        0 => reply.u8(0),
        1 => {
            let ((from, size), (to, space)) = (request.input(0), request.output(0));
            let mut text = vec![0; size.min(space).min(MOST) as usize];
            p.mem.read_bytes(from, &mut text).map_err(|_| result::INVALID_ADDRESS)?;
            p.mem.write_bytes(to, &text).map_err(|_| result::INVALID_ADDRESS)?;
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `notif`: alarms that a program sets for later. There are none, and none can be set.
fn alarms(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    const NO_ROOM: u32 = 187 | 100 << 9;
    match request.command {
        500 | 510 => return Err(NO_ROOM),
        520 => reply.u32(0),
        530 | 540 | 1000 | 1010 | 1020 => {}
        1030 => reply.service(Simple {
            name: "notification events",
            run: |p, request, reply| match request.command {
                0 => {
                    event(p, reply, false);
                    Ok(())
                }
                _ => Err(UNKNOWN_COMMAND),
            },
        }),
        1040 => {
            // A program that was opened by one would get it here.
            let (at, size) = request.output(0);
            p.mem.write_bytes(at, &vec![0; size.min(0x400) as usize]).map_err(|_| result::INVALID_ADDRESS)?;
            reply.u8(0);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `bgtc`: work while the console sleeps, which it never does here.
fn background_work(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        1 | 2 | 5 | 11 | 12 | 15 | 101 | 102 => {}
        3 | 14 => event(p, reply, false),
        // Whether it works in half a sleep.
        4 | 6 | 13 | 103 => reply.u8(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `btm:u`: devices without wires, such as balls that are controllers. None is near.
fn bluetooth(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple { name: "btm core", run: bluetooth_core }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn bluetooth_core(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        // Events for what is found, what connects, and what it offers.
        0 | 17 | 26 | 33 => {
            reply.u8(1);
            event(p, reply, false);
        }
        1..=4 | 6..=8 | 10..=13 | 18 | 19 | 21 | 23..=25 | 27..=30 | 32 | 34..=37 => {}
        5 | 9 | 14..=16 | 20 | 22 | 31 => reply.u8(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn bluetooth_low_energy(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0..=8 => {}
        9 => event(p, reply, false),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `audctl`: how loud everything is, from 0 to 15. The frontend decides that.
fn audio_control(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    const MOST: u32 = 15;
    match request.command {
        0 | 3 => reply.u32(MOST),
        1 | 6..=8 | 10 | 13..=16 | 20 | 22 | 24 | 26 | 30 | 31 => {}
        2 | 21 => reply.u32(MOST),
        4 | 5 | 17 | 18 | 23 => reply.u8(0),
        // Stereo.
        9 | 12 => reply.u32(1),
        11 | 19 | 25 | 27 => reply.u32(0),
        34 => event(p, reply, false),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `audrec:u`: recording what is heard, which is not possible.
fn recorders(_: &mut Process, request: &Request, _: &mut Reply) -> Answer {
    const NO_DEVICE: u32 = 153 | 1 << 9;
    match request.command {
        0 => Err(NO_DEVICE),
        _ => Err(UNKNOWN_COMMAND),
    }
}

/// `set:cal`: numbers and keys from when the console was made. This one was not, so they are all zero.
fn made_with(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    /// Larger than each of them.
    const MOST: u64 = 0x1000;
    if !(0..=50).contains(&request.command) {
        return Err(UNKNOWN_COMMAND);
    }
    if let Some(&(at, size)) = request.outputs.first() {
        p.mem.write_bytes(at, &vec![0; size.min(MOST) as usize]).map_err(|_| result::INVALID_ADDRESS)?;
    }
    reply.bytes(&[0; 0x20]);
    Ok(())
}

fn performance(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 | 6 => {}
        1 => event(p, reply, false),
        2 | 3 | 5 => reply.u32(0),
        4 => event(p, reply, false),
        7 => reply.u32(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `fgm`: wishes for how fast parts of the console run.
fn speed_requests(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple {
            name: "fgm request",
            run: |p, request, reply| {
                match request.command {
                    0 => event(p, reply, false),
                    1 | 3 => {}
                    2 => reply.u32(0),
                    _ => return Err(UNKNOWN_COMMAND),
                }
                Ok(())
            },
        }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `arp:r`: how programs were started, of which only this one is known.
fn launch_details(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    /// Inside of the console.
    const STORAGE: u8 = 3;
    match request.command {
        0 | 1 => {
            reply.u64(p.program_id);
            reply.u32(0);
            reply.bytes(&[STORAGE, STORAGE, 0, 0]);
        }
        3 => reply.u64(p.program_id),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `olsc:u`: copies of saves with the maker of the console. Nothing is ever sent.
fn online_saves(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 | 14 => {}
        13 => reply.u8(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// `psc:m`: being told before the console sleeps.
fn power_states(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple {
            name: "psc module",
            run: |p, request, reply| {
                match request.command {
                    0 => event(p, reply, false),
                    // Awake.
                    1 => {
                        reply.u32(0);
                        reply.u32(0);
                    }
                    2..=4 => {}
                    _ => return Err(UNKNOWN_COMMAND),
                }
                Ok(())
            },
        }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_open() {
        for name in ["ngct:u", "notif:a", "btm:u", "arp:r", "psc:m"] {
            assert!(find(name).is_some(), "{name}");
        }
        assert!(find("nothing").is_none());
    }
}
