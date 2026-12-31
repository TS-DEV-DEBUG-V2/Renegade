// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/roots.rs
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

//! Which storage buffer an address belongs to. Programs take the start of a buffer from the constants of the driver and
//! add something to it, so whoever follows these sums knows the buffer of nearly every access. Otherwise each one has to
//! look through all of them, and with hundreds of accesses in a program the drivers of hosts take many seconds for that.

use super::{bit, bits, Constant, Known};

/// Marks a register that has a constant with something added to it. No program has a buffer with this number.
const MOVED: (u32, u32) = (u32::MAX, 0);

/// The same constant, but no longer its exact value.
fn moved((from, more): Constant) -> Option<Constant> {
    matches!(more, None | Some(MOVED)).then_some((from, Some(MOVED)))
}

pub(super) fn is_moved(constant: Constant) -> bool {
    constant.1 == Some(MOVED)
}

/// What is still true if a register can have one of two values.
fn either(x: Constant, y: Constant) -> Option<Constant> {
    if x == y { Some(x) } else { moved(x).filter(|x| Some(*x) == moved(y)) }
}

/// Leaves what is also true in `other`.
pub(super) fn keep_common(known: &mut Known, other: &Known) {
    known.retain(|r, constant| match other.get(r).and_then(|o| either(*constant, *o)) {
        Some(both) => {
            *constant = both;
            true
        }
        None => false,
    });
}

/// The buffer and word that the address in a register comes from.
pub(super) fn root(known: &Known, register: u32) -> Option<(u32, u32)> {
    known.get(&(register as u8)).and_then(|&c| moved(c)).map(|c| c.0)
}

/// What the register that an instruction writes to has afterwards, if that is a sum with a constant in it, or a copy.
pub(super) fn after(w: u64, known: &Known) -> Option<Constant> {
    let top = (w >> 48) as u32;
    let register = |at: u32| known.get(&(bits(w, at, 8) as u8)).copied();
    let constant = || Some(((bits(w, 34, 5), bits(w, 20, 14)), None));
    let second = || match w >> 60 {
        5 => register(20),
        4 => constant(),
        _ => None,
    };
    // With two addresses in it, nobody knows which one is the start.
    let sum = |x: Option<Constant>, y: Option<Constant>| {
        let is_start = |c: &Constant| super::memory::is_start(c.0);
        match (x.filter(is_start), y.filter(is_start)) {
            (Some(one), None) | (None, Some(one)) => moved(one),
            _ => None,
        }
    };
    match (top >> 8, top & 0xf8) {
        (0x5c, 0x98) => register(20),
        (0x5c | 0x4c | 0x38 | 0x39, 0x10) if bits(w, 48, 2) == 0 => sum(register(8), second()),
        // The first one is shifted.
        (0x5c | 0x4c, 0x18) if !bit(w, 48) => sum(None, second()),
        (0x5b | 0x4b, 0xd0) => sum(None, second()),
        (0x1c | 0x1d, _) if bits(w, 52, 3) == 0 && !bit(w, 56) => sum(register(8), None),
        // Products with an addend.
        (0x5a | 0x4a | 0x34 | 0x35, 0..=0x7f) if !bit(w, 52) => sum(None, register(39)),
        (0x52, 0..=0x7f) if !bit(w, 52) => sum(None, constant()),
        (0x5b, 0..=0x3f) | (0x36 | 0x37, 0..=0x3f) if bits(w, 50, 3) == 0 && !bit(w, 37) => sum(None, register(39)),
        (0x4e, _) if bits(w, 50, 2) == 0 => sum(None, register(39)),
        (0x51, 0..=0x7f) if bits(w, 50, 2) == 0 => sum(None, constant()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Constant = ((0, 160), None);

    #[test]
    fn sums_keep_the_start() {
        let known = Known::from([(2, START), (3, ((0, 164), None)), (4, ((3, 5), None))]);
        let add = |a: u64, b: u64| 0x5c10_u64 << 48 | b << 20 | a << 8 | 1;
        assert_eq!(after(add(2, 9), &known), Some(((0, 160), Some(MOVED))));
        assert_eq!(after(add(9, 2), &known), Some(((0, 160), Some(MOVED))));
        // Something that is no address does not matter.
        assert_eq!(after(add(4, 2), &known), Some(((0, 160), Some(MOVED))));
        // Two starts, a difference, and none.
        assert_eq!(after(add(2, 3), &known), None);
        assert_eq!(after(add(9, 2) | 1 << 48, &known), None);
        assert_eq!(after(add(9, 8), &known), None);
        // A copy stays exact.
        assert_eq!(after(0x5c98_u64 << 48 | 2 << 20 | 1, &known), Some(START));
    }

    #[test]
    fn ways_that_meet() {
        let moved = (START.0, Some(MOVED));
        let mut known = Known::from([(1, START), (2, START), (3, START), (4, moved)]);
        keep_common(&mut known, &Known::from([(1, START), (2, moved), (3, ((0, 164), None)), (5, START)]));
        assert_eq!(known, Known::from([(1, START), (2, moved)]));
        assert_eq!(root(&known, 2), Some(START.0));
        // A texture with its sampler is not an address.
        assert_eq!(root(&Known::from([(1, ((0, 160), Some((0, 164))))]), 1), None);
    }
}
