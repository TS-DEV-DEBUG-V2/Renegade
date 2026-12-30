// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/counters.rs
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

//! What the GPU counts while it draws, and draws that depend on it. Programs ask how much of an object could be seen, and
//! leave it out if that is nothing. Here everything counts as seen: too much is drawn rather than too little.

use crate::{address, release, Host, Registers};

/// Registers of the area that is drawn on, and of what a draw consists of.
const AREA: usize = 0x300;
const TOPOLOGY: usize = 0x586;
/// Address and kind of the condition for draws.
const CONDITION: usize = 0x554;
/// Starts a count over.
pub const RESET: usize = 0x54c;

#[derive(Default)]
pub struct Counters {
    samples: u64,
    vertices: u64,
    primitives: u64,
}

/// How many primitives there are at most.
fn primitives(topology: u32, vertices: u64) -> u64 {
    match topology & 0xffff {
        0 => vertices,
        1 => vertices / 2,
        2 => vertices,
        3 => vertices.saturating_sub(1),
        4 => vertices / 3,
        5 | 6 | 9 => vertices.saturating_sub(2),
        7 => vertices / 4,
        8 => vertices.saturating_sub(2) / 2,
        10 => vertices / 4,
        11 => vertices.saturating_sub(3),
        12 => vertices / 6,
        13 => vertices.saturating_sub(4) / 2,
        _ => 1,
    }
}

impl Counters {
    pub fn add(&mut self, r: &Registers, vertices: u32) {
        let (w, h) = (r[AREA] >> 16, r[AREA + 1] >> 16);
        self.samples += (w as u64 * h as u64).max(1);
        self.vertices += vertices as u64;
        self.primitives += primitives(r[TOPOLOGY], vertices as u64);
    }

    pub fn reset(&mut self, which: u32) {
        const SAMPLES: u32 = 1;
        const PRIMITIVES: u32 = 0x12;
        match which {
            SAMPLES => self.samples = 0,
            PRIMITIVES => self.primitives = 0,
            _ => {}
        }
    }

    /// The semaphore of the 3D and compute engines, which can also report these.
    pub fn report(&self, r: &Registers, host: &mut dyn Host, value: u32) {
        const RELEASE: u32 = 0;
        const COUNTER: u32 = 2;
        let at = address(r, 0x6c0);
        let short = value >> 28 & 1 != 0;
        let count = match value >> 23 & 0x1f {
            1 | 5 => self.vertices,
            2 => self.samples,
            3 | 0x12 => self.primitives,
            _ => 0,
        };
        match value & 3 {
            RELEASE => release(host, at, r[0x6c2] as u64, short),
            COUNTER => release(host, at, count, short),
            _ => {}
        }
    }
}

/// Whether what comes now is to be drawn at all.
pub fn is_wanted(r: &Registers, host: &dyn Host) -> bool {
    const NEVER: u32 = 0;
    const NOT_ZERO: u32 = 2;
    const EQUAL: u32 = 3;
    const DIFFERENT: u32 = 4;
    const NEXT: u64 = 16;
    let at = address(r, CONDITION);
    let count = |at: u64| {
        let mut bytes = [0; 8];
        host.read(at, &mut bytes).then_some(u64::from_le_bytes(bytes))
    };
    match r[CONDITION + 2] {
        // Before anything was set, it is not a condition.
        NEVER => at == 0,
        NOT_ZERO => count(at) != Some(0),
        kind @ (EQUAL | DIFFERENT) => match (count(at), count(at + NEXT)) {
            (Some(x), Some(y)) => (x == y) == (kind == EQUAL),
            _ => true,
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Memory(Vec<u8>);

    impl Host for Memory {
        fn read(&self, at: u64, out: &mut [u8]) -> bool {
            let from = self.0.get(at as usize..at as usize + out.len());
            from.map(|from| out.copy_from_slice(from)).is_some()
        }

        fn write(&mut self, at: u64, data: &[u8]) -> bool {
            self.0[at as usize..at as usize + data.len()].copy_from_slice(data);
            true
        }

        fn increment_syncpoint(&mut self, _: u32) {}

        fn time(&self) -> u64 {
            7
        }
    }

    #[test]
    fn counts_decide_about_draws() {
        const SAMPLES: u32 = 2 << 23 | 2;
        let (mut memory, mut r) = (Memory(vec![0; 0x100]), vec![0; crate::METHODS]);
        let mut counters = Counters::default();
        assert!(is_wanted(&r, &memory));
        (r[AREA], r[AREA + 1], r[TOPOLOGY]) = (4 << 16, 3 << 16, 4);
        // Nothing was drawn between the first two reports, and something before the third one.
        for (i, draws) in [0, 0, 1].into_iter().enumerate() {
            (0..draws).for_each(|_| counters.add(&r, 6));
            r[0x6c1] = 0x20 + i as u32 * 16;
            counters.report(&r, &mut memory, SAMPLES);
        }
        assert_eq!(memory.0[0x40..0x50], [12, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]);
        let mut wanted = |at: u32, kind: u32| {
            (r[CONDITION + 1], r[CONDITION + 2]) = (at, kind);
            is_wanted(&r, &memory)
        };
        assert!(wanted(0x20, 3) && !wanted(0x20, 4) && !wanted(0x30, 3) && wanted(0x30, 4));
        assert!(!wanted(0x20, 2) && wanted(0x40, 2) && !wanted(0x20, 0) && wanted(0x20, 1));
        assert_eq!((counters.primitives, counters.vertices), (2, 6));
        counters.reset(1);
        assert_eq!(counters.samples, 0);
    }
}
