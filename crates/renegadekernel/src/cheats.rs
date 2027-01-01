// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/cheats.rs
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

//! Cheats: small programs that change the memory of a game while it runs, in the form that is used on consoles.

mod machine;
mod read;

use std::time::{Duration, Instant};

use machine::{Machine, World};
pub use read::read;
use renegadecpu::mem::Memory;

use crate::places::Places;
use crate::Process;

/// One cheat of a file.
#[derive(Clone, Debug)]
pub struct Cheat {
    pub name: String,
    /// Others need it, so nobody has to turn it on.
    pub is_always: bool,
    operations: Vec<Operation>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Region {
    Main,
    Heap,
    Alias,
    /// All of the address space.
    Everything,
}

impl Region {
    fn numbered(number: u32) -> Option<Region> {
        [Region::Main, Region::Heap, Region::Alias, Region::Everything].get(number as usize).copied()
    }
}

/// A place in memory: the sum of what is there.
#[derive(Clone, Debug)]
struct To {
    region: Option<Region>,
    register: Option<u8>,
    fixed: u64,
}

#[derive(Clone, Debug)]
enum Value {
    Fixed(u64),
    Register(u8),
    Memory(To),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Math {
    Add,
    Subtract,
    Multiply,
    Left,
    Right,
    And,
    Or,
    Not,
    Xor,
    Copy,
    FloatAdd,
    FloatSubtract,
    FloatMultiply,
    FloatDivide,
}

impl Math {
    fn numbered(number: u32) -> Option<Math> {
        use Math::*;
        let all = [
            Add, Subtract, Multiply, Left, Right, And, Or, Not, Xor, Copy, FloatAdd, FloatSubtract, FloatMultiply, FloatDivide,
        ];
        all.get(number as usize).copied()
    }
}

#[derive(Clone, Debug)]
enum Condition {
    /// All of these are held.
    Buttons(u32),
    Memory { width: u8, at: To, compare: u8, value: Value },
    Register { width: u8, compare: u8, left: u8, right: Value },
    /// With memory at the sum of two registers.
    Sum { width: u8, compare: u8, left: u8, at: [u8; 2] },
}

/// Widths are in bytes. `then` is added to the register of the place afterwards.
#[derive(Clone, Debug)]
enum Operation {
    Store { width: u8, to: To, value: Value, then: u8 },
    /// With one more register for the place.
    StoreBy { width: u8, to: To, by: u8, value: Value, then: u8 },
    If(Condition),
    Else,
    End,
    Loop(u8, u32),
    Again,
    Set(u8, u64),
    Load { width: u8, into: u8, from: To },
    Math { width: u8, into: u8, math: Math, left: u8, right: Value },
    /// Puts a register away, or gets it back.
    Keep { how: u8, into: u8, from: u8 },
    KeepAll { how: u8, which: u16 },
    Shared { place: u8, writes: bool, register: u8 },
}

/// The cheats that are turned on for a program.
pub(crate) struct Running {
    cheats: Vec<Cheat>,
    machine: Machine,
    next: Instant,
}

/// Consoles do the same.
const EVERY: Duration = Duration::from_millis(83);

struct Guest<'a> {
    places: &'static Places,
    mem: &'a Memory,
    main: u64,
    buttons: u64,
}

impl World for Guest<'_> {
    fn start(&self, region: Region) -> u64 {
        match region {
            Region::Main => self.main,
            Region::Heap => self.places.heap.0,
            Region::Alias => self.places.alias.0,
            Region::Everything => 0,
        }
    }

    fn read(&self, at: u64, width: u8) -> Option<u64> {
        let mut bytes = [0; 8];
        self.mem.read_bytes(at, &mut bytes[..width as usize]).ok()?;
        Some(u64::from_le_bytes(bytes))
    }

    fn write(&mut self, at: u64, width: u8, value: u64) {
        let bytes = &value.to_le_bytes()[..width as usize];
        // Many write the same again and again, and code that did not change need not be compiled again.
        if self.read(at, width).is_some_and(|old| old.to_le_bytes()[..width as usize] != *bytes) {
            let _ = self.mem.write_forced(at, bytes);
        }
    }

    fn buttons(&self) -> u64 {
        self.buttons
    }
}

impl Process {
    /// Runs these from now on.
    pub fn set_cheats(&mut self, cheats: Vec<Cheat>) {
        self.cheats = (!cheats.is_empty()).then(|| Running { cheats, machine: Machine::new(), next: Instant::now() });
    }

    /// Does what cheats do, if it is time for it.
    pub(crate) fn cheat(&mut self, now: Instant) {
        let Some(mut running) = self.cheats.take_if(|c| c.next <= now) else { return };
        // The loader comes first, and the program itself after it.
        let main = self.modules.get(1).or(self.modules.first()).map_or(0, |m| m.0);
        let mut guest = Guest { places: self.places, mem: &self.mem, main, buttons: self.system.controller.buttons };
        let Running { cheats, machine, next } = &mut running;
        cheats.retain(|cheat| {
            let ends = machine.run(cheat, &mut guest);
            if !ends {
                renegadelog::warn!(Kernel, "The cheat \"{}\" never ends, and is turned off", cheat.name);
            }
            ends
        });
        *next = now + EVERY;
        self.cheats = Some(running);
    }
}
