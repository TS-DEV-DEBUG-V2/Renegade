// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/storage.rs
//   Part of: renegademaxwell - the guest's GPU: command engines, textures and shader translation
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

//! Storage buffers: guest memory that shaders read and write by address. What they write stays with the renderer until
//! something else may want to see it.

use super::*;

#[derive(Default)]
pub(super) struct Buffers {
    /// Size and hash of what the renderer has, by address.
    known: HashMap<u64, (u32, u64)>,
    /// Buffers that shaders wrote to: their size and GPU address.
    changed: HashMap<u64, (u32, u64)>,
    /// The buffers of the last draw or job.
    last: Vec<(u64, u32, u64)>,
}

fn hash(data: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

impl ThreeD {
    /// The storage buffers of some stages. Where they start and end is added to the first constant buffer.
    pub(super) fn storage(&mut self, host: &mut dyn Host, stages: &[(Stage, &Shader)], setup: &mut Vec<u8>) -> Vec<Storage> {
        const MOST: u32 = 1 << 28;
        self.storage.last.clear();
        let mut all = Vec::new();
        for &(stage, shader) in stages {
            let regions = shader.regions();
            if regions.is_empty() && shader.uses_storage().0 {
                self.report(format!("a {stage:?} shader whose storage buffers cannot be found"));
            }
            for (buffer, word) in regions {
                let data = self.read_constants(host, stage, buffer, word * 4, 12);
                let word = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
                let at = ((word(1) as u64) << 32 | word(0) as u64) & 0xff_ffff_ffff;
                let size = word(2).next_multiple_of(4);
                let place = host.locate(at).filter(|_| at != 0 && at % 4 == 0 && size != 0 && size <= MOST);
                let found = place.and_then(|place| self.buffer(host, at, place, size));
                let used = if found.is_some() { size } else { 0 };
                [at as u32, used, 0, 0].iter().for_each(|v| setup.extend_from_slice(&v.to_le_bytes()));
                if let Some(place) = place.filter(|_| found.is_some()) {
                    self.storage.last.push((place, size, at));
                }
                all.push(found.unwrap_or(Storage { at: 0, size: 0, data: None }));
            }
        }
        all
    }

    fn buffer(&mut self, host: &mut dyn Host, at: u64, place: u64, size: u32) -> Option<Storage> {
        let have = Storage { at: place, size, data: None };
        if self.storage.changed.get(&place).is_some_and(|c| c.0 == size) {
            return Some(have);
        }
        let end = place + size as u64;
        if self.storage.changed.iter().any(|(&other, c)| other < end && place < other + c.0 as u64) {
            self.settle(host);
        }
        let known = self.storage.known.get(&place).copied().filter(|k| k.0 == size);
        if known.is_some() && host.unchanged(at, size as usize) {
            return Some(have);
        }
        host.watch(at, size as usize);
        let mut data = vec![0; size as usize];
        if !host.read(at, &mut data) {
            return None;
        }
        let new = (size, hash(&data));
        if known == Some(new) {
            return Some(have);
        }
        self.storage.known.insert(place, new);
        Some(Storage { data: Some(data), ..have })
    }

    /// Remembers what the last draw or job may have changed.
    pub(super) fn wrote(&mut self, stages: &[(Stage, &Shader)]) {
        if stages.iter().any(|s| s.1.uses_storage().1) {
            self.storage.changed.extend(self.storage.last.iter().map(|&(place, size, at)| (place, (size, at))));
        }
    }

    /// Puts what shaders wrote in guest memory, before anything else looks at it.
    pub fn settle(&mut self, host: &mut dyn Host) {
        if self.storage.changed.is_empty() {
            return;
        }
        let changed: Vec<_> = std::mem::take(&mut self.storage.changed).into_iter().collect();
        let wanted: Vec<_> = changed.iter().map(|&(place, (size, _))| (place, size)).collect();
        let all = host.renderer().map(|r| r.storage(&wanted)).unwrap_or_default();
        for ((place, (size, at)), data) in changed.into_iter().zip(all) {
            let Some(data) = data else { continue };
            self.storage.known.insert(place, (size, hash(&data)));
            host.write(at, &data);
        }
        // Textures may be made of it.
        self.epoch += 1;
    }

    /// The same if any of it is in one of these ranges, by GPU address and size.
    pub fn settle_for(&mut self, host: &mut dyn Host, ranges: impl IntoIterator<Item = (u64, u64)>) {
        if self.storage.changed.is_empty() {
            return;
        }
        let is_changed = |(at, size): (u64, u64)| {
            let Some(place) = host.locate(at).filter(|_| size != 0) else { return false };
            self.storage.changed.iter().any(|(&other, c)| other < place + size && place < other + c.0 as u64)
        };
        if ranges.into_iter().any(is_changed) {
            self.settle(host);
        }
    }

    /// Settles what a draw reads, apart from textures and storage buffers.
    pub(super) fn settle_for_draw(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool) {
        if self.storage.changed.is_empty() {
            return;
        }
        let mut ranges: Vec<_> = self.constants.iter().flatten().map(|&(at, size)| (at, size as u64)).collect();
        if indexed {
            let size = 1u64 << r[0x5f6].min(2);
            ranges.push((address(r, 0x5f2) + r[0x5f7] as u64 * size, r[0x5f8] as u64 * size));
        }
        for i in (0..32).filter(|i| r[0x700 + i * 4] >> 12 & 1 != 0) {
            let (start, end) = (address(r, 0x701 + i * 4), address(r, 0x7c0 + i * 2) + 1);
            ranges.push((start, end.saturating_sub(start)));
        }
        const CONDITION: (usize, u64) = (0x554, 32);
        ranges.push((address(r, CONDITION.0), CONDITION.1));
        self.settle_for(host, ranges);
    }
}
