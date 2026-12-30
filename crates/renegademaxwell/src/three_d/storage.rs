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

use super::ranges::Ranges;
use super::*;
use crate::fingerprint;

#[derive(Default)]
pub(super) struct Buffers {
    /// Size and hash of what the renderer has, by address, and what tells of writes since then.
    known: HashMap<u64, (u32, u64, Option<u64>)>,
    /// Buffers that shaders wrote to.
    changed: Ranges,
    /// The buffers of the last draw or job.
    last: Vec<(u64, u32, u64)>,
    /// What the renderer got, or gave back, last.
    copies: HashMap<u64, Vec<u8>>,
    pub later: later::Later,
}

impl Buffers {
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty() || !self.later.is_empty()
    }

    /// Whether shaders wrote something that was not asked for yet.
    pub fn has_new(&self) -> bool {
        !self.changed.is_empty()
    }

    /// All buffers that shaders wrote to, also in order.
    pub fn take_changes(&mut self) -> (Ranges, Vec<(u64, (u32, u64))>) {
        (self.changed.clone(), self.changed.take())
    }

    /// The buffer that shaders wrote to and that all of a range is in, with its size.
    pub fn holding(&self, place: u64, size: u64) -> Option<(u64, u32)> {
        self.changed.holding(place, size).or_else(|| self.later.holding(place, size))
    }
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
                all.push(found.unwrap_or(Storage { at: 0, size: 0, data: None, kept: None }));
            }
        }
        all
    }

    pub(super) fn buffer(&mut self, host: &mut dyn Host, at: u64, place: u64, size: u32) -> Option<Storage> {
        let have = Storage { at: place, size, data: None, kept: None };
        if self.storage.changed.has(place, size) || self.storage.later.has(place, size) {
            // The program may have written to another part of it since then.
            let known = self.storage.known.get(&place);
            if known.is_none_or(|k| k.2.is_none() || host.unchanged(at, size as usize, k.2)) {
                return Some(have);
            }
        }
        let end = place + size as u64;
        self.settle_places(host, &[(place, end)]);
        let known = self.storage.known.get(&place).copied().filter(|k| k.0 == size);
        if known.is_some_and(|k| host.unchanged(at, size as usize, k.2)) {
            return Some(have);
        }
        let watch = host.watch(at, size as usize);
        let mut data = vec![0; size as usize];
        if !host.read(at, &mut data) {
            return None;
        }
        let hash = fingerprint::of(&data);
        self.storage.known.insert(place, (size, hash, watch));
        if known.is_some_and(|k| k.1 == hash) {
            return Some(have);
        }
        self.storage.copies.insert(place, data.clone());
        Some(Storage { data: Some(data), ..have })
    }

    /// A buffer that is going to be filled from its start to its end, so that what is in it does not matter.
    pub(super) fn buffer_to_fill(&mut self, host: &mut dyn Host, at: u64, place: u64, size: u32) -> Option<Storage> {
        let is_known = self.storage.known.get(&place).is_some_and(|k| k.0 == size);
        let end = place + size as u64;
        if !is_known || self.storage.changed.touching(place, end).any(|(other, _)| other != place) {
            return self.buffer(host, at, place, size);
        }
        // Nothing of what was there stays.
        self.storage.copies.remove(&place);
        Some(Storage { at: place, size, data: None, kept: None })
    }

    /// Remembers what the last draw or job may have changed.
    pub(super) fn wrote(&mut self, stages: &[(Stage, &Shader)]) {
        if stages.iter().any(|s| s.1.uses_storage().1) {
            let Buffers { changed, last, .. } = &mut self.storage;
            last.iter().for_each(|&(place, size, at)| changed.insert(place, (size, at)));
        }
    }

    /// The same for buffers that are not in `last`, as places with their sizes and addresses.
    pub(super) fn wrote_to(&mut self, buffers: Vec<(u64, (u32, u64))>) {
        buffers.into_iter().for_each(|(place, buffer)| self.storage.changed.insert(place, buffer));
    }

    /// Puts what shaders wrote in guest memory, before anything else looks at it.
    pub fn settle(&mut self, host: &mut dyn Host) {
        self.deliver(host, true);
        if self.storage.has_new() {
            let (_, changed) = self.storage.take_changes();
            self.bring_back(host, changed);
        }
    }

    /// The same for the buffers that have something in one of these parts of guest memory, from start to end.
    fn settle_places(&mut self, host: &mut dyn Host, places: &[(u64, u64)]) {
        // Older results come first.
        if places.iter().any(|p| self.storage.later.touches(p.0, p.1)) {
            self.deliver(host, true);
        }
        let mut wanted: Vec<_> = places.iter().flat_map(|p| self.storage.changed.touching(p.0, p.1)).collect();
        if !wanted.is_empty() {
            wanted.sort();
            wanted.dedup();
            wanted.iter().for_each(|w| self.storage.changed.remove(w.0));
            self.bring_back(host, wanted);
        }
    }

    pub(super) fn bring_back(&mut self, host: &mut dyn Host, changed: Vec<(u64, (u32, u64))>) {
        let wanted: Vec<_> = changed.iter().map(|&(place, (size, _))| (place, size)).collect();
        let all = host.renderer().map(|r| r.storage(&wanted)).unwrap_or_default();
        self.put_back(host, changed, all);
    }

    pub(super) fn put_back(&mut self, host: &mut dyn Host, places: Vec<(u64, (u32, u64))>, all: Vec<Option<Vec<u8>>>) {
        for ((place, (size, at)), data) in places.into_iter().zip(all) {
            let Some(data) = data else { continue };
            self.storage.known.insert(place, (size, fingerprint::of(&data), None));
            let old = self.storage.copies.get(&place).map(|old| &old[..]);
            for (start, end) in merge::changes(old, &data) {
                host.write(at + start as u64, &data[start..end]);
            }
            self.storage.copies.insert(place, data);
        }
        // Textures may be made of it.
        self.epoch += 1;
    }

    /// The same for what is in one of these ranges, by GPU address and size.
    pub fn settle_for(&mut self, host: &mut dyn Host, ranges: impl IntoIterator<Item = (u64, u64)>) {
        if !self.storage.has_changes() {
            return;
        }
        let ranges: Vec<_> = ranges.into_iter().collect();
        if ranges.iter().any(|&(at, size)| self.storage.later.writes(at, size)) {
            self.deliver(host, true);
        }
        let place = |(at, size): (u64, u64)| host.locate(at).filter(|_| size != 0).map(|place| (place, place + size));
        let places: Vec<_> = ranges.into_iter().filter_map(place).collect();
        self.settle_places(host, &places);
    }

    /// Settles the constants that programs read, which are often only a small part of what is there for them.
    pub(super) fn settle_constants(&mut self, r: &Registers, host: &mut dyn Host, stages: &[(Stage, &Shader)]) {
        if !self.storage.has_changes() {
            return;
        }
        let mut ranges = Vec::new();
        for &(stage, shader) in stages {
            let buffers = &self.constants[stage_index(stage)];
            let mut add = |buffer: u32, from: u32, size: u32| {
                if let Some(&(at, length)) = buffers.get(buffer as usize).filter(|b| from < b.1) {
                    ranges.push((at + from as u64, size.min(length - from) as u64));
                }
            };
            for (&buffer, &size) in &shader.constants {
                // Programs that find their constants by number seem to read all. The end is only there because sizes are
                // rounded up, and may be the start of something else.
                const ANY: u32 = 0x1_0000;
                const PADDING: u32 = 0x100;
                let length = buffers.get(buffer as usize).map_or(0, |b| b.1);
                add(buffer, 0, if size >= ANY { length.saturating_sub(PADDING - 1).max(1) } else { size });
            }
            shader.regions().into_iter().for_each(|(buffer, word)| add(buffer, word * 4, 12));
            for handle in shader.textures.iter().map(|t| t.handle).chain(shader.images.iter().map(|i| i.handle)) {
                add(handle.buffer.unwrap_or(r[0x982] & 0x1f), handle.word * 4, 4);
                handle.sampler.into_iter().for_each(|(buffer, word)| add(buffer, word * 4, 4));
            }
        }
        self.settle_for(host, ranges);
    }

    /// Settles what a draw reads, apart from vertices, constants, textures and storage buffers.
    pub(super) fn settle_for_draw(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool) {
        if !self.storage.has_changes() {
            return;
        }
        let mut ranges = Vec::new();
        if indexed {
            let size = 1u64 << r[0x5f6].min(2);
            ranges.push((address(r, 0x5f2) + r[0x5f7] as u64 * size, r[0x5f8] as u64 * size));
        }
        const CONDITION: (usize, u64) = (0x554, 32);
        ranges.push((address(r, CONDITION.0), CONDITION.1));
        self.settle_for(host, ranges);
    }
}
