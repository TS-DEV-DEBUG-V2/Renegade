// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/warm.rs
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

//! Vector registers that are still in host registers. Every result goes to memory at once, so memory is always right, and
//! nobody has to write anything back when a block ends or something unusual happens. But reading a result from there again
//! takes the host much longer than the calculation itself, and in most code every step needs the one before.

use super::asm::RBX;
use super::emit::{v, Block};
use super::vector::{scalar, NONE, PF3};

/// Nothing else uses these.
const FIRST: u8 = 8;
const COUNT: usize = 8;

#[derive(Clone, Copy, Default)]
struct Slot {
    guest: Option<u8>,
    /// How many bits at the bottom can be something else than zero.
    bits: u32,
    /// The number of the last instruction that used it.
    used: usize,
}

#[derive(Default)]
pub(super) struct Warm {
    slots: [Slot; COUNT],
    /// The guest registers that the current instruction wrote here, by bits.
    fresh: u32,
}

/// Guest registers, and where they are.
pub(super) type Places = Vec<(u8, u8)>;

impl Warm {
    pub fn all(&self) -> Places {
        (FIRST..).zip(&self.slots).filter_map(|(host, s)| s.guest.map(|guest| (guest, host))).collect()
    }

    fn cool(&mut self, guest: u8) {
        self.slots.iter_mut().filter(|s| s.guest == Some(guest)).for_each(|s| s.guest = None);
    }

    /// The host's registers have something else now.
    pub fn cool_all(&mut self) {
        self.slots = Default::default();
    }

    /// An instruction starts.
    pub fn start(&mut self) {
        self.fresh = 0;
    }

    /// An instruction wrote a register, maybe only in memory.
    pub fn written(&mut self, guest: u8) {
        if self.fresh >> guest & 1 == 0 {
            self.cool(guest);
        }
    }

    /// The same for one on vectors and floats, which may have written any that it names.
    pub fn done(&mut self, word: u32) {
        const SEVERAL: [u32; 2] = [0x0c, 0x0d];
        if SEVERAL.contains(&(word >> 24 & 0xbf)) {
            self.cool_all();
        } else {
            self.written(word as u8 & 31);
        }
    }
}

impl Block {
    /// Where a guest register is, if it is not only in memory, and how many bits of it can be something else than zero.
    pub(super) fn find(&mut self, guest: u8) -> Option<(u8, u32)> {
        let now = self.now;
        let i = self.warm.slots.iter().position(|s| s.guest == Some(guest))?;
        self.warm.slots[i].used = now;
        Some((FIRST + i as u8, self.warm.slots[i].bits))
    }

    /// Notes that `xmm` is what memory has for a guest register, as `bits` with zeros above.
    pub(super) fn keep(&mut self, guest: u8, xmm: u8, bits: u32) {
        let slots = &self.warm.slots;
        let i = slots.iter().position(|s| s.guest == Some(guest));
        let i = i.unwrap_or_else(|| (0..COUNT).min_by_key(|&i| slots[i].guest.map_or(0, |_| slots[i].used + 1)).unwrap());
        self.warm.slots[i] = Slot { guest: Some(guest), bits, used: self.now };
        self.warm.fresh |= 1 << guest;
        self.copy_xmm(FIRST + i as u8, xmm);
    }

    /// The instruction knows more about what it just wrote.
    pub(super) fn only_scalar(&mut self, guest: u8, double: bool) {
        let bits = if double { 64 } else { 32 };
        self.warm.slots.iter_mut().filter(|s| s.guest == Some(guest)).for_each(|s| s.bits = bits);
    }

    /// Loads a scalar with zeros above.
    pub(super) fn load_scalar(&mut self, xmm: u8, guest: u8, double: bool) {
        match self.find(guest) {
            Some((host, bits)) if bits <= if double { 64 } else { 32 } => self.copy_xmm(xmm, host),
            Some((host, _)) if double => self.a.sse(PF3, false, &[0x0f, 0x7e], xmm, host),
            Some((host, _)) => {
                self.zero(xmm);
                self.a.sse(PF3, false, &[0x0f, 0x10], xmm, host);
            }
            None => self.a.sse_mem(scalar(double), false, &[0x0f, 0x10], xmm, RBX, v(guest)),
        }
    }

    /// An operation that reads the bottom of a guest register.
    pub(super) fn with_guest(&mut self, prefix: u8, op: u8, xmm: u8, guest: u8) {
        match self.find(guest) {
            Some((host, _)) => self.a.sse(prefix, false, &[0x0f, op], xmm, host),
            None => self.a.sse_mem(prefix, false, &[0x0f, op], xmm, RBX, v(guest)),
        }
    }

    pub(super) fn load_vec(&mut self, xmm: u8, guest: u8, full: bool) {
        match (self.find(guest), full) {
            (Some((host, bits)), _) if full || bits <= 64 => self.copy_xmm(xmm, host),
            (Some((host, _)), _) => self.a.sse(PF3, false, &[0x0f, 0x7e], xmm, host),
            (None, true) => self.a.sse_mem(NONE, false, &[0x0f, 0x10], xmm, RBX, v(guest)),
            (None, false) => self.a.sse_mem(PF3, false, &[0x0f, 0x7e], xmm, RBX, v(guest)),
        }
    }

    /// After a slow path: gets everything from memory, and goes on.
    pub(super) fn warm_up(&mut self, places: Places, resume: u64) {
        for (guest, host) in places {
            self.a.sse_mem(NONE, false, &[0x0f, 0x10], host, RBX, v(guest));
        }
        self.a.jump_to(resume);
    }
}
