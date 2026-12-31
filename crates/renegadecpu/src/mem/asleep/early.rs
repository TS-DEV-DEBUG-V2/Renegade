// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem/asleep/early.rs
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

//! Writes to results that are still on their way. Programs often have one buffer with a part for each picture, and prepare
//! the next part while the GPU's work on the last one comes back. Waiting for that would hold up the program in every
//! picture. Such a write happens at once instead, and what comes later leaves it alone.

use std::collections::BTreeMap;

use super::{Fault, Memory, Results};

/// What the program wrote to results before they came, as starts and ends, by the start of the result.
#[derive(Default)]
pub(super) struct Early(BTreeMap<u64, Vec<(u64, u64)>>);

impl Early {
    fn add(&mut self, result: u64, from: u64, to: u64) {
        let parts = self.0.entry(result).or_default();
        // Most programs write one word after the other.
        match parts.last_mut() {
            Some(last) if last.1 == from => last.1 = to,
            _ => parts.push((from, to)),
        }
    }

    pub fn forget(&mut self, result: u64) {
        self.0.remove(&result);
    }

    /// What is left of a range without the parts that the program wrote.
    fn around(&self, from: u64, to: u64) -> Vec<(u64, u64)> {
        let mut own: Vec<_> = self.0.values().flatten().copied().filter(|p| p.0 < to && from < p.1).collect();
        own.sort_unstable();
        let (mut left, mut at) = (Vec::new(), from);
        for (start, end) in own {
            if at < start {
                left.push((at, start));
            }
            at = at.max(end);
        }
        if at < to {
            left.push((at, to));
        }
        left
    }
}

impl Results {
    /// The starts of all results in a range, if there are any and all of them are on their way.
    fn coming(&self, from: u64, to: u64) -> Option<Vec<u64>> {
        let near = self.all.range(from.saturating_sub(self.longest).min(to)..to);
        let own: Vec<_> = near.filter(|(_, r)| from < r.0).collect();
        (!own.is_empty() && own.iter().all(|(_, r)| r.1 != 0)).then(|| own.into_iter().map(|(&start, _)| start).collect())
    }
}

impl Memory {
    /// Writes for the program to results that did not come yet. `None` if there are none there, or some that nobody asked for.
    #[cold]
    pub(in crate::mem) fn write_early(&self, addr: u64, data: &[u8]) -> Option<Result<(), Fault>> {
        let end = addr.checked_add(data.len() as u64)?;
        // The results cannot come while this is locked.
        let mut results = self.tables.asleep.results();
        let own = results.coming(addr, end)?;
        let done = self.space().store(addr, data, true);
        if done.is_ok() {
            own.into_iter().for_each(|result| results.early.add(result, addr, end));
        }
        Some(done)
    }

    /// Writes a result that came, except where the program wrote in the meantime.
    pub fn write_result(&self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        let results = self.tables.asleep.results();
        if results.early.0.is_empty() {
            return self.write_behind(addr, data);
        }
        for (from, to) in results.early.around(addr, addr + data.len() as u64) {
            self.write_behind(from, &data[(from - addr) as usize..(to - addr) as usize])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::Perm;

    #[test]
    fn early_writes_stay() {
        const BASE: u64 = 0x10_0000;
        let mem = Memory::new();
        mem.map(BASE, 0x4000, Perm::RW, 0).unwrap();
        if !mem.sleep(BASE + 0x100, 0x1000, true) {
            return;
        }
        // Nobody answers calls here, so waiting would end with the wrong contents.
        mem.write(BASE + 0x200, [1u8; 4]).unwrap();
        mem.write(BASE + 0x204, [2u8; 4]).unwrap();
        mem.write(BASE + 0x0fe, [3u8; 4]).unwrap();
        mem.write(BASE + 0x800, [4u8; 4]).unwrap();
        mem.write_result(BASE + 0x100, &[9; 0x1000]).unwrap();
        mem.is_back(BASE + 0x100, 0x1000);
        assert_eq!(mem.read(BASE + 0x1fc), Ok([9u8, 9, 9, 9, 1, 1, 1, 1, 2, 2, 2, 2, 9, 9, 9, 9]));
        assert_eq!(mem.read(BASE + 0x0fc), Ok([0u8, 0, 3, 3, 3, 3, 9, 9]));
        assert_eq!(mem.read(BASE + 0x7fc), Ok([9u8, 9, 9, 9, 4, 4, 4, 4, 9, 9, 9, 9]));

        // The next result is a new one, and may change everything.
        assert!(mem.sleep(BASE + 0x100, 0x1000, true));
        mem.write_result(BASE + 0x100, &[7; 0x1000]).unwrap();
        mem.is_back(BASE + 0x100, 0x1000);
        assert_eq!(mem.read(BASE + 0x200), Ok([7u8; 8]));
    }

    #[test]
    fn pages_that_cannot_be_written_stay_as_they_are() {
        const BASE: u64 = 0x10_0000;
        let mem = Memory::new();
        mem.map(BASE, 0x1000, Perm::R, 0).unwrap();
        if mem.sleep(BASE, 0x100, true) {
            assert!(mem.write(BASE, [1u8; 4]).is_err());
            mem.write_result(BASE, &[5; 0x100]).unwrap();
            mem.is_back(BASE, 0x100);
            assert_eq!(mem.read(BASE), Ok([5u8; 4]));
        }
    }
}
