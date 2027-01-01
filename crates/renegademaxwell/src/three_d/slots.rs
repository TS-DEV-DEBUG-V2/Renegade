// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/slots.rs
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

//! What is known about each place for a constant buffer. Most draws have the same buffers in most places as the one before,
//! and then none of the questions about them has to be asked again.

use super::*;

/// The contents that a program got from a place.
struct Given {
    at: u64,
    length: u32,
    size: u32,
    /// The writes of the GPU until then.
    writes: u64,
    data: Arc<Kept>,
}

#[derive(Default)]
struct Slot {
    /// Address and size of what shaders did not write to, with the time of `Slots::now` and the list of commands.
    clean: (u64, u32, u64, u64),
    given: Option<Given>,
}

pub(super) struct Slots(Box<[Slot]>);

impl Default for Slots {
    fn default() -> Slots {
        Slots((0..STAGES * CONSTANT_BUFFERS).map(|_| Slot::default()).collect())
    }
}

impl Slots {
    fn of(&mut self, stage: Stage, buffer: u32) -> Option<&mut Slot> {
        self.0.get_mut(stage_index(stage) * CONSTANT_BUFFERS + buffer as usize).filter(|_| (buffer as usize) < CONSTANT_BUFFERS)
    }
}

impl ThreeD {
    /// Whether nothing in a constant buffer is only known to the renderer. `false` if that takes a closer look.
    pub(super) fn is_clean(&mut self, host: &dyn Host, stage: Stage, buffer: u32) -> bool {
        let Some(&(at, length)) = self.constants[stage_index(stage)].get(buffer as usize) else { return true };
        let key = (at, length, self.storage.news(), self.list);
        let Some(slot) = self.slots.of(stage, buffer) else { return true };
        if slot.clean == key {
            return true;
        }
        let is_clean = length == 0
            || !self.storage.has_changes()
            || host.locate(at).is_some_and(|place| !self.storage.may_touch(place, at, length as u64));
        if is_clean {
            slot.clean = key;
        }
        is_clean
    }

    /// A constant buffer as a program gets it, of which it can read `size` bytes.
    pub(super) fn constant(&mut self, host: &mut dyn Host, stage: Stage, buffer: u32, size: u32) -> Arc<Kept> {
        let (at, whole) = self.constants[stage_index(stage)].get(buffer as usize).copied().unwrap_or_default();
        let length = whole.min(size);
        let is_clean = self.is_clean(host, stage, buffer);
        let (writes, list) = (host.writes(), self.list);
        let slot = self.slots.of(stage, buffer);
        let given = slot.and_then(|s| s.given.as_mut()).filter(|g| (g.at, g.length, g.size) == (at, length, size));
        // Each list starts without any, see `next_list`.
        if let Some(given) = given.filter(|g| is_clean && (length == 0 || host.unwritten(at, length as usize, g.writes))) {
            given.writes = writes;
            given.data.again();
            return given.data.clone();
        }
        let base = self.kept_constants.get(host, list, at, length, size);
        if !is_clean {
            return self.with_shared(host, at, length, base);
        }
        if let Some(slot) = self.slots.of(stage, buffer) {
            slot.given = Some(Given { at, length, size, writes, data: base.clone() });
        }
        base
    }

    /// The program may change anything between two lists of commands.
    pub fn next_list(&mut self) {
        self.list += 1;
        self.slots.0.iter_mut().for_each(|s| s.given = None);
    }
}
