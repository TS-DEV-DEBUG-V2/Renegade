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

/// A buffer whose contents the renderer has.
#[derive(Clone, Copy)]
struct Known {
    size: u32,
    hash: u64,
    /// What tells of writes since then. `None` if it is not watched.
    watch: Option<u64>,
    /// Whether the contents came from the renderer, and nobody could have written there since.
    is_back: bool,
    worth: worth::Worth,
    /// The list of commands when it was right, and the writes of the GPU until then.
    right: (u64, u64),
}

#[derive(Default)]
pub(super) struct Buffers {
    /// What the renderer has, by address.
    known: HashMap<u64, Known>,
    /// Buffers that shaders wrote to.
    pub(super) changed: Ranges,
    pub(super) quiet: quiet::Quiet,
    /// The buffers of the last draw or job.
    last: Vec<(u64, u32, u64)>,
    /// What the renderer got, or gave back, last.
    copies: HashMap<u64, Vec<u8>>,
    pub later: later::Later,
    pub made: shared::Made,
    mixed: mixed::Mixed,
    pub(super) windows: windows::Windows,
}

impl Buffers {
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty() || !self.later.is_empty()
    }

    /// Goes up when shaders wrote to more places than before.
    pub fn news(&self) -> u64 {
        self.changed.news + self.later.news
    }

    /// Whether shaders wrote something that was not asked for yet.
    pub fn has_new(&self) -> bool {
        !self.changed.is_empty()
    }

    /// All buffers that shaders wrote to, in order.
    pub fn take_changes(&mut self) -> Vec<(u64, (u32, u64))> {
        self.changed.take()
    }

    /// Whether anything that shaders wrote may be between two places, or is going to be written there.
    pub fn may_touch(&self, place: u64, at: u64, size: u64) -> bool {
        self.changed.may_touch(place, place + size) || self.later.may_touch(place, place + size) || self.later.writes(at, size)
    }

    /// The buffers that shaders wrote to and that have something between two places.
    pub fn touching(&self, from: u64, to: u64) -> Vec<(u64, (u32, u64))> {
        self.changed.touching(from, to).chain(self.later.touching(from, to)).collect()
    }

    /// Whether the program did not write to a buffer after shaders did.
    pub fn is_right(&self, host: &dyn Host, place: u64, at: u64, size: u32) -> bool {
        let is_untouched = || self.known.get(&place).is_none_or(|k| k.is_back || host.unchanged(at, size as usize, k.watch));
        self.quiet.has(place, size) || is_untouched() || self.is_same(host, place, at, size)
    }

    /// Whether memory still has what it had when the renderer got a buffer. Watches cannot tell small ones apart that are
    /// next to each other.
    fn is_same(&self, host: &dyn Host, place: u64, at: u64, size: u32) -> bool {
        let Some(copy) = self.copies.get(&place).filter(|c| c.len() == size as usize) else { return false };
        let mut part = [0; 512];
        (at..).step_by(part.len()).zip(copy.chunks(part.len())).all(|(at, copy)| {
            let part = &mut part[..copy.len()];
            host.read(at, part) && *part == *copy
        })
    }

    /// The buffer that shaders wrote to and that all of a range is in, with its size.
    pub fn holding(&self, place: u64, size: u64) -> Option<(u64, u32)> {
        self.changed.holding(place, size).or_else(|| self.later.holding(place, size))
    }
}

/// Forgets the buffers that are all inside of one that gets new contents, which has what was in them.
fn replace(changed: &mut Ranges, quiet: &mut quiet::Quiet, place: u64, size: u32) {
    let end = place + size as u64;
    let is_inside = |&(from, (length, _)): &(u64, (u32, u64))| from != place && place <= from && from + length as u64 <= end;
    for (old, _) in changed.touching(place, end).filter(is_inside).collect::<Vec<_>>() {
        changed.remove(old);
        quiet.is_back(old);
    }
}

impl ThreeD {
    /// The storage buffers of some stages. Where they start and end is added to the first constant buffer.
    pub(super) fn storage(&mut self, host: &mut dyn Host, stages: &[(Stage, &Shader)], setup: &mut Vec<u8>) -> Vec<Storage> {
        const MOST: u32 = 1 << 28;
        self.storage.last.clear();
        let mut wanted = Vec::new();
        for &(stage, shader) in stages {
            let (regions, writes) = (shader.regions(), shader.uses_storage().1);
            if regions.is_empty() && shader.uses_storage().0 {
                self.report(format!("a {stage:?} shader whose storage buffers cannot be found"));
            }
            for (buffer, word) in regions {
                let data = self.read_constants(host, stage, buffer, word * 4, 12);
                let word = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
                let at = ((word(1) as u64) << 32 | word(0) as u64) & 0xff_ffff_ffff;
                let size = word(2).next_multiple_of(4);
                let place = host.locate(at).filter(|_| at != 0 && at % 4 == 0 && size != 0 && size <= MOST);
                wanted.push((at, place, size, writes));
            }
        }
        let places: Vec<_> = wanted.iter().map(|w| (w.1.unwrap_or(0), if w.1.is_some() { w.2 } else { 0 })).collect();
        let mut all = Vec::new();
        for (i, (mut at, place, mut size, writes)) in wanted.into_iter().enumerate() {
            let place = place.map(|place| {
                let window = self.window(host, (at, place, size), writes, &places, i);
                (at, size) = (window.0, window.2);
                window.1
            });
            let found = place.and_then(|place| self.buffer(host, at, place, size, writes));
            let used = if found.is_some() { size } else { 0 };
            [at as u32, used, 0, 0].iter().for_each(|v| setup.extend_from_slice(&v.to_le_bytes()));
            if let Some(place) = place.filter(|_| found.is_some()) {
                self.storage.last.push((place, size, at));
            }
            all.push(found.unwrap_or(Storage { at: 0, size: 0, data: None, kept: None, parts: Vec::new() }));
        }
        all
    }

    pub(super) fn buffer(&mut self, host: &mut dyn Host, at: u64, place: u64, size: u32, writes: bool) -> Option<Storage> {
        let mut have = Storage { at: place, size, data: None, kept: None, parts: Vec::new() };
        if self.storage.changed.has(place, size) || self.storage.later.has(place, size) {
            // The program may have written to another part of it since then.
            if self.storage.is_right(host, place, at, size) {
                return Some(have);
            }
        }
        let end = place + size as u64;
        let parts = self.parts_of(host, at, place, size, writes).unwrap_or_else(|| {
            self.settle_places(host, &[(place, end)]);
            Vec::new()
        });
        let right = (self.list, host.writes());
        let mut known = self.storage.known.get_mut(&place).filter(|k| k.size == size);
        let is_same = known.as_mut().is_some_and(|k| {
            let is_right = !k.is_back && k.right.0 == right.0 && host.unwritten(at, size as usize, k.right.1);
            let is_same = is_right || host.unchanged(at, size as usize, k.watch);
            if is_same && !is_right {
                k.worth.saved(size as usize);
            }
            if is_same {
                k.right = right;
            }
            is_same
        });
        if is_same {
            have.parts = self.storage.mixed.new_parts(place, parts, true);
            return Some(have);
        }
        let mut worth = known.as_ref().map(|k| k.worth).unwrap_or_default();
        let hash_before = known.as_ref().map(|k| k.hash);
        let is_worth_it = hash_before.is_none() || worth.again();
        let watch = if is_worth_it {
            renegadelog::count!("watch storage", size);
            host.watch(at, size as usize)
        } else {
            None
        };
        let mut data = vec![0; size as usize];
        if !host.read(at, &mut data) {
            return None;
        }
        let hash = fingerprint::of(&data);
        self.storage.known.insert(place, Known { size, hash, watch, is_back: false, worth, right });
        let has_all = hash_before == Some(hash);
        have.parts = self.storage.mixed.new_parts(place, parts, has_all);
        if has_all {
            return Some(have);
        }
        self.storage.copies.insert(place, data.clone());
        Some(Storage { data: Some(data), ..have })
    }

    /// A buffer that is going to be filled from its start to its end, so that what is in it does not matter.
    pub(super) fn buffer_to_fill(&mut self, host: &mut dyn Host, at: u64, place: u64, size: u32) -> Option<Storage> {
        let is_known = self.storage.known.get(&place).is_some_and(|k| k.size == size);
        let end = place + size as u64;
        if !is_known || self.storage.changed.touching(place, end).any(|(other, _)| other != place) {
            return self.buffer(host, at, place, size, true);
        }
        // Nothing of what was there stays.
        self.storage.copies.remove(&place);
        self.storage.mixed.forget(place);
        Some(Storage { at: place, size, data: None, kept: None, parts: Vec::new() })
    }

    /// Remembers what the last draw or job may have changed.
    pub(super) fn wrote(&mut self, stages: &[(Stage, &Shader)]) {
        if stages.iter().any(|s| s.1.uses_storage().1) {
            let is_job = stages.iter().all(|s| s.0 == Stage::Compute);
            let Buffers { changed, last, made, quiet, mixed, .. } = &mut self.storage;
            for &(place, size, at) in last.iter() {
                replace(changed, quiet, place, size);
                mixed.forget(place);
                changed.insert(place, (size, at));
                quiet.wrote(place, size);
                if is_job { made.by_job(place) } else { made.by_draw(place) }
            }
        }
    }

    /// The same for buffers that are not in `last`, as places with their sizes and addresses.
    pub(super) fn wrote_to(&mut self, buffers: Vec<(u64, (u32, u64))>) {
        for (place, buffer) in buffers {
            replace(&mut self.storage.changed, &mut self.storage.quiet, place, buffer.0);
            self.storage.mixed.forget(place);
            self.storage.changed.insert(place, buffer);
            self.storage.quiet.wrote(place, buffer.0);
            self.storage.made.by_job(place);
        }
    }

    /// Puts what shaders wrote in guest memory, before anything else looks at it.
    #[track_caller]
    pub fn settle(&mut self, host: &mut dyn Host) {
        self.deliver(host, true);
        if self.storage.has_new() {
            let changed = self.storage.take_changes();
            self.bring_back(host, changed);
        }
    }

    /// The same for the buffers that have something in one of these parts of guest memory, from start to end.
    #[track_caller]
    pub(super) fn settle_places(&mut self, host: &mut dyn Host, places: &[(u64, u64)]) {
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

    #[track_caller]
    pub(super) fn bring_back(&mut self, host: &mut dyn Host, changed: Vec<(u64, (u32, u64))>) {
        let wanted: Vec<_> = changed.iter().map(|&(place, (size, _))| (place, size)).collect();
        let all = renegadelog::waits::wait("results", || host.renderer().map(|r| r.storage(&wanted))).unwrap_or_default();
        self.put_back(host, changed, all);
    }

    pub(super) fn put_back(&mut self, host: &mut dyn Host, places: Vec<(u64, (u32, u64))>, all: Vec<Option<Vec<u8>>>) {
        for ((place, (size, at)), data) in places.into_iter().zip(all.into_iter().chain(std::iter::repeat(None))) {
            self.storage.quiet.is_back(place);
            let Some(data) = data else {
                host.is_back(at, size as usize);
                continue;
            };
            let (hash, old) = (fingerprint::of(&data), self.storage.known.get(&place));
            let worth = old.map(|k| k.worth).unwrap_or_default();
            self.storage.known.insert(place, Known { size, hash, watch: None, is_back: true, worth, right: (0, 0) });
            let old = self.storage.copies.get(&place).map(|old| &old[..]);
            for (start, end) in merge::changes(old, &data) {
                host.write_result(at + start as u64, &data[start..end]);
            }
            host.is_back(at, size as usize);
            self.storage.copies.insert(place, data);
        }
    }

    /// The same for what is in one of these ranges, by GPU address and size.
    #[track_caller]
    pub fn settle_for(&mut self, host: &mut dyn Host, ranges: impl IntoIterator<Item = (u64, u64)>) {
        if !self.storage.has_changes() {
            return;
        }
        let may_touch = |&(at, size): &(u64, u64)| {
            size != 0 && host.locate(at).map_or(true, |place| self.storage.may_touch(place, at, size))
        };
        let ranges: Vec<_> = ranges.into_iter().filter(may_touch).collect();
        if ranges.is_empty() {
            return;
        }
        if ranges.iter().any(|&(at, size)| self.storage.later.writes(at, size)) {
            self.deliver(host, true);
        }
        let place = |(at, size): (u64, u64)| host.locate(at).filter(|_| size != 0).map(|place| (place, place + size));
        let places: Vec<_> = ranges.into_iter().filter_map(place).collect();
        self.settle_places(host, &places);
    }

    /// Settles the constants that programs read, which are often only a small part of what is there for them.
    #[track_caller]
    pub(super) fn settle_constants(&mut self, r: &Registers, host: &mut dyn Host, stages: &[(Stage, &Shader)]) {
        if !self.storage.has_changes() {
            return;
        }
        let mut ranges = Vec::new();
        for &(stage, shader) in stages {
            let handles = shader.textures.iter().map(|t| t.handle).chain(shader.images.iter().map(|i| i.handle));
            let others = handles.flat_map(|h| [Some(h.buffer.unwrap_or(r[0x982] & 0x1f)), h.sampler.map(|s| s.0)]).flatten();
            let of_regions = shader.regions().into_iter().map(|r| r.0);
            let used = shader.constants.keys().copied().chain(of_regions).chain(others).fold(0u32, |all, b| all | 1 << (b & 31));
            if (0..32).filter(|b| used >> b & 1 != 0).all(|buffer| self.is_clean(host, stage, buffer)) {
                continue;
            }
            let buffers = &self.constants[stage_index(stage)];
            let mut add = |buffer: u32, from: u32, size: u32| {
                if let Some(&(at, length)) = buffers.get(buffer as usize).filter(|b| from < b.1) {
                    ranges.push((at + from as u64, size.min(length - from) as u64));
                }
            };
            for (&buffer, &size) in &shader.constants {
                // What the renderer has can stay there.
                let place = buffers.get(buffer as usize).copied().unwrap_or_default();
                if self.shared(host, place.0, place.1.min(size)).is_some() {
                    continue;
                }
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
