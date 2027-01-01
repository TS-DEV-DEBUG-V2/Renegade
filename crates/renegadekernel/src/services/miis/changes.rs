// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/miis/changes.rs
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

//! What programs change about the Miis of the user. The frontend hears of it, and keeps them.

use super::stored::{from_file, to_file, FILE, ID};
use super::{Answer, Mii, MOST, NOT_FOUND, NOT_UPDATED, SIZE};
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

/// There is no room for more.
const FULL: u32 = 126 | 5 << 9;
/// What was given is not a Mii, or not a file with them.
const INVALID: u32 = 126 | 109 << 9;
const INVALID_FILE: u32 = 126 | 112 << 9;

/// Puts one at another place. The others stay in their order.
fn move_to(miis: &mut Vec<Mii>, id: &[u8], place: usize) -> Answer {
    let old = miis.iter().position(|m| m.id[..] == *id).ok_or(NOT_FOUND)?;
    let mii = miis.remove(old);
    miis.insert(place.min(miis.len()), mii);
    Ok(())
}

fn add_or_replace(miis: &mut Vec<Mii>, mii: Mii) -> Answer {
    match miis.iter().position(|m| m.id == mii.id) {
        Some(old) => miis[old] = mii,
        None if miis.len() >= MOST => return Err(FULL),
        None => miis.push(mii),
    }
    Ok(())
}

pub fn run(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    let data = &request.data[..];
    let mut miis = p.system.miis.clone();
    match request.command {
        // How one looks by now, in the system's own form.
        10 => {
            let old = Mii::from_stored(data).ok_or(NOT_FOUND)?;
            let now = miis.iter().find(|m| m.id == old.id).ok_or(NOT_FOUND)?;
            if *now == old {
                return Err(NOT_UPDATED);
            }
            reply.bytes(&now.stored());
        }
        // The place of one by its number, or -1.
        11 => {
            let id = data.get(..16).ok_or(NOT_FOUND)?;
            reply.u32(miis.iter().position(|m| m.id[..] == *id).map_or(u32::MAX, |i| i as u32));
        }
        // Only one of the two orders has the number of a Mii.
        12 => match (data.get(..16), data.get(4..20)) {
            (_, Some(id)) if miis.iter().any(|m| m.id[..] == *id) => move_to(&mut miis, id, request.u32(0) as usize)?,
            (Some(id), _) => move_to(&mut miis, id, request.u32(16) as usize)?,
            _ => return Err(NOT_FOUND),
        },
        13 => add_or_replace(&mut miis, Mii::from_stored(data).ok_or(INVALID)?)?,
        14 => {
            let id = data.get(..16).ok_or(NOT_FOUND)?;
            let place = miis.iter().position(|m| m.id[..] == *id).ok_or(NOT_FOUND)?;
            miis.remove(place);
        }
        // Empties it.
        17 => miis.clear(),
        18 => {
            let (at, size) = request.input(0);
            let mut file = vec![0; (size as usize).min(FILE)];
            p.mem.read_bytes(at, &mut file).map_err(|_| result::INVALID_ADDRESS)?;
            miis = from_file(&file, &miis).ok_or(INVALID_FILE)?;
        }
        19 => {
            let (at, size) = request.output(0);
            let file = to_file(&miis);
            p.mem.write_bytes(at, &file[..file.len().min(size as usize)]).map_err(|_| result::INVALID_ADDRESS)?;
        }
        // From one form to the other.
        24 => reply.bytes(&Mii::from_core(data).ok_or(INVALID)?.bytes()),
        25 => reply.bytes(&Mii::from_bytes(data.get(..SIZE).ok_or(INVALID)?).ok_or(INVALID)?.stored()[..ID]),
        // A copy of one, which gets its own number.
        26 => {
            let mut mii = Mii::from_bytes(data).ok_or(INVALID)?;
            while miis.iter().any(|m| m.id == mii.id) {
                let next = u64::from_le_bytes(std::array::from_fn(|i| mii.id[i])).wrapping_add(1);
                mii.id[..8].copy_from_slice(&next.to_le_bytes());
                mii = Mii::new(mii.id, &mii.name.clone()).with(&mii.look);
            }
            add_or_replace(&mut miis, mii)?;
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    if miis != p.system.miis {
        renegadelog::info!(Service, "The program changed the Miis, and there are {} now", miis.len());
        p.system.miis = miis;
        if let Some(tell) = &p.system.tell_miis {
            tell(&p.system.miis);
        }
    }
    Ok(())
}

#[test]
fn miis_can_be_moved_and_replaced() {
    let mut all: Vec<Mii> = (1..5).map(|i| Mii::new([i; 16], &i.to_string())).collect();
    let id = all[0].id;
    move_to(&mut all, &id, 2).unwrap();
    assert_eq!(all.iter().map(|m| &m.name[..]).collect::<String>(), "2314");
    move_to(&mut all, &id, 99).unwrap();
    assert_eq!(move_to(&mut all, &[9; 16], 0), Err(NOT_FOUND));
    add_or_replace(&mut all, Mii { name: "x".into(), ..Mii::new([2; 16], "") }).unwrap();
    assert_eq!(all.iter().map(|m| &m.name[..]).collect::<String>(), "x341");
}
