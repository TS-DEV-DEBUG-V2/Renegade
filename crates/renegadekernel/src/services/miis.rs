// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/miis.rs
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

//! `mii`: the figures that users make of themselves. The frontend has them, and programs can read what they look like: a
//! name, and a number for each part of the face. How a part is drawn is not in there.

use super::Simple;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

mod changes;
mod stored;

type Answer = Result<(), u32>;

const NOT_UPDATED: u32 = 126 | 3 << 9;
const NOT_FOUND: u32 = 126 | 4 << 9;

const SIZE: usize = 0x58;
/// Where the looks start, after the number and the name.
const LOOK: usize = 0x27;
/// As long as the console allows, in units of UTF-16.
pub const LONGEST_NAME: usize = 10;
/// As many as the console has room for.
pub const MOST: usize = 100;

/// What a byte of the looks is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Part {
    Color = 0x27, Gender, Height, Build,
    Face = 0x2d, Skin, Wrinkles, Makeup, Hair, HairColor, HairFlip,
    Eyes, EyeColor, EyeSize, EyeHeight, EyeTurn, EyeX, EyeY,
    Brows, BrowColor, BrowSize, BrowHeight, BrowTurn, BrowX, BrowY,
    Nose, NoseSize, NoseY,
    Mouth, MouthColor, MouthSize, MouthHeight, MouthY,
    BeardColor, Beard, Mustache, MustacheSize, MustacheY,
    Glasses, GlassesColor, GlassesSize, GlassesY,
    Mole, MoleSize, MoleX, MoleY,
}

/// The smallest, usual and largest value of each byte from `LOOK` on.
const LIMITS: [(u8, u8, u8); SIZE - LOOK] = [
    // Favorite color, gender, height, build, kind, region.
    (0, 0, 11), (0, 0, 1), (0, 64, 127), (0, 64, 127), (0, 0, 0), (0, 0, 0),
    // Face, its color, wrinkles and makeup. Hair, its color, and whether it is turned around.
    (0, 0, 11), (0, 0, 9), (0, 0, 11), (0, 0, 11), (0, 33, 131), (0, 0, 99), (0, 0, 1),
    // Eyes.
    (0, 2, 59), (0, 8, 99), (0, 4, 7), (0, 3, 6), (0, 4, 7), (0, 2, 12), (0, 12, 18),
    // Eyebrows.
    (0, 6, 23), (0, 0, 99), (0, 4, 8), (0, 3, 6), (0, 6, 11), (0, 2, 12), (3, 10, 18),
    // Nose and mouth.
    (0, 1, 17), (0, 4, 8), (0, 9, 18), (0, 23, 35), (0, 19, 99), (0, 4, 8), (0, 3, 6), (0, 13, 18),
    // Beard and mustache.
    (0, 0, 99), (0, 0, 5), (0, 0, 5), (0, 4, 8), (0, 10, 16),
    // Glasses and a mole. The last byte is always zero.
    (0, 0, 19), (0, 8, 99), (0, 4, 7), (0, 10, 20), (0, 0, 1), (0, 4, 8), (0, 2, 16), (0, 20, 30), (0, 0, 0),
];

#[derive(Clone, PartialEq, Debug)]
pub struct Mii {
    /// Must not be zero.
    pub id: [u8; 16],
    pub name: String,
    look: [u8; SIZE - LOOK],
}

impl Mii {
    /// One with usual looks. Programs refuse those whose number is not marked as a UUID, and some then stop, so it gets
    /// the marks if it has none.
    pub fn new(mut id: [u8; 16], name: &str) -> Mii {
        if id[8] >> 6 != 2 {
            id[6] = id[6] & 0x0f | 0x40;
            id[8] = id[8] & 0x3f | 0x80;
        }
        Mii { id, name: name.into(), look: LIMITS.map(|l| l.1) }
    }

    /// With these looks, as `look` gave them. What is missing stays as usual, and nothing is outside of what programs know.
    pub fn with(mut self, look: &[u8]) -> Mii {
        for ((to, from), limits) in self.look.iter_mut().zip(look).zip(LIMITS) {
            *to = (*from).clamp(limits.0, limits.2);
        }
        self
    }

    pub fn look(&self) -> &[u8] {
        &self.look
    }

    pub fn get(&self, part: Part) -> u8 {
        self.look[part as usize - LOOK]
    }

    pub fn set(&mut self, part: Part, value: u8) {
        let (least, _, most) = Mii::limits(part);
        self.look[part as usize - LOOK] = value.clamp(least, most);
    }

    /// The smallest, usual and largest value.
    pub fn limits(part: Part) -> (u8, u8, u8) {
        LIMITS[part as usize - LOOK]
    }

    /// As programs get it.
    fn bytes(&self) -> [u8; SIZE] {
        let mut all = [0; SIZE];
        all[..16].copy_from_slice(&self.id);
        let mut at = 0;
        for letter in self.name.chars() {
            let mut units = [0; 2];
            let units = letter.encode_utf16(&mut units);
            if at + units.len() > LONGEST_NAME {
                break;
            }
            for unit in units {
                all[0x10 + at * 2..][..2].copy_from_slice(&unit.to_le_bytes());
                at += 1;
            }
        }
        all[LOOK..].copy_from_slice(&self.look);
        all
    }
}

fn usual() -> Mii {
    Mii::new(*b"Renegade Mii 001", "Renegade")
}

pub fn run(_: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    match request.command {
        0 => reply.service(Simple { name: "mii database", run: database }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn database(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    /// Of the places to look at: what the user made.
    const MADE: u32 = 1;
    let miis = &p.system.miis;
    match request.command {
        // Whether it changed, is full, or is damaged.
        0 | 20 => reply.u8(0),
        1 => reply.u8((miis.len() >= MOST) as u8),
        2 => reply.u32(if request.u32(0) & MADE != 0 { miis.len() as u32 } else { 0 }),
        // All of them, with and without where they are from, which is 0. The last two have the system's own form.
        3 | 4 | 8 | 9 => {
            let (at, room) = request.output(0);
            let is_stored = request.command > 4;
            let each = if is_stored { stored::STORED } else { SIZE } + if matches!(request.command, 3 | 8) { 4 } else { 0 };
            let is_wanted = request.u32(0) & MADE != 0;
            let mut list = Vec::new();
            for mii in miis.iter().take(if is_wanted { room as usize / each } else { 0 }) {
                if is_stored { list.extend_from_slice(&mii.stored()) } else { list.extend_from_slice(&mii.bytes()) }
                list.resize(list.len().next_multiple_of(each), 0);
            }
            p.mem.write_bytes(at, &list).map_err(|_| result::INVALID_ADDRESS)?;
            reply.u32((list.len() / each) as u32);
        }
        // How one looks by now.
        5 => {
            let old = request.data.get(..SIZE).ok_or(NOT_FOUND)?;
            let now = miis.iter().find(|m| m.id[..] == old[..16]).ok_or(NOT_FOUND)?.bytes();
            if now[..] == *old {
                return Err(NOT_UPDATED);
            }
            reply.bytes(&now);
        }
        6 | 7 => reply.bytes(&usual().bytes()),
        21 => {
            let id = request.data.get(..16).ok_or(NOT_FOUND)?;
            reply.u32(miis.iter().position(|m| m.id[..] == *id).ok_or(NOT_FOUND)? as u32);
        }
        // Two that only damage it for tests, and the version that the program knows.
        15 | 16 | 22 => {}
        _ => return changes::run(p, request, reply),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_stay_in_their_limits() {
        let wild = Mii::new([1; 16], "x").with(&[255; 200]);
        assert!(wild.look.iter().zip(LIMITS).all(|(&v, l)| v == l.2));
        assert_eq!(Mii::new([1; 16], "x").with(&[]), Mii::new([1; 16], "x"));
        assert!(LIMITS.iter().all(|l| l.0 <= l.1 && l.1 <= l.2));
    }

    #[test]
    fn numbers_are_ones_that_programs_accept() {
        for id in [[0; 16], [255; 16], *b"Renegade Mii 001"] {
            let bytes = Mii::new(id, "x").bytes();
            assert_eq!((bytes[6] >> 4, bytes[8] >> 6), (4, 2));
        }
    }

    #[test]
    fn parts_are_where_programs_look() {
        // The places of some parts, from the first to the last.
        let places = [(Part::Build, 0x2a), (Part::Hair, 0x31), (Part::Eyes, 0x34), (Part::Brows, 0x3b), (Part::Nose, 0x42),
            (Part::Mouth, 0x45), (Part::Beard, 0x4b), (Part::Glasses, 0x4f), (Part::MoleY, 0x56)];
        for (part, at) in places {
            let mut mii = Mii::new([1; 16], "x");
            mii.set(part, Mii::limits(part).2);
            assert_eq!(mii.bytes()[at], Mii::limits(part).2, "{part:?}");
        }
    }

    #[test]
    fn long_names_end_with_a_whole_letter() {
        let bytes = Mii::new([1; 16], "123456789😀").bytes();
        assert_eq!((bytes[0x20], bytes[0x22], bytes[0x24]), (b'9', 0, 0));
    }
}
