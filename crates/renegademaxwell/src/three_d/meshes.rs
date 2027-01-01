// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/meshes.rs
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

//! Meshes that were read before and that nobody has written to since. Most of what a game draws is the same as in the last
//! picture, and reading and unpacking it again would take longer than everything else about a draw.

use std::hash::Hash;

use rustc_hash::FxHashMap;

use super::*;
use crate::fingerprint;

/// Points, lines or triangles, as a list of vertices.
pub(super) struct List {
    pub topology: Topology,
    /// Counted from the first vertex that is used.
    pub indices: Arc<Kept>,
    /// The first vertex and the last one.
    pub first: u32,
    pub last: u32,
}

/// Something made of guest memory.
struct Entry<T> {
    made: T,
    /// Where it comes from, and what tells of writes to that.
    sources: Vec<(u64, usize, Option<u64>)>,
    /// The fingerprint of what was there.
    print: u64,
    /// How often in a row something wrote there, or close to it. What changes all the time is not worth watching.
    changes: u32,
    last_use: u64,
    /// The list of commands when it was right, and the writes of the GPU until then.
    right: (u64, u64),
}

struct Cache<K, T> {
    entries: FxHashMap<K, Entry<T>>,
    clock: u64,
    scratch: Vec<u8>,
}

impl<K, T> Default for Cache<K, T> {
    fn default() -> Self {
        Cache { entries: FxHashMap::default(), clock: 0, scratch: Vec::new() }
    }
}

/// The fingerprint of all sources together. `None` if some are not there.
fn print_of(host: &dyn Host, scratch: &mut Vec<u8>, sources: impl Iterator<Item = (u64, usize)>) -> Option<u64> {
    let mut all = 0u64;
    for (at, size) in sources {
        if scratch.len() < size {
            scratch.resize(size, 0);
        }
        if !host.read(at, &mut scratch[..size]) {
            return None;
        }
        all = all.rotate_left(17).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ fingerprint::of(&scratch[..size]);
    }
    Some(all)
}

impl<K: Hash + Eq, T: Clone> Cache<K, T> {
    /// What was made for `key`, or makes it anew. `same` says whether two are equal, and `again` that one is used again.
    fn get(
        &mut self,
        host: &mut dyn Host,
        list: u64,
        key: K,
        sources: impl FnOnce() -> Vec<(u64, usize)>,
        make: impl FnOnce(&mut dyn Host) -> Result<T, String>,
        same: impl FnOnce(&T, &T) -> bool,
        again: impl FnOnce(&T),
    ) -> Result<T, String> {
        /// Writes in a row before it is not watched any more, and until it is again.
        const PATIENCE: u32 = 4;
        const PAUSE: u32 = 256;
        const SWEEP: u64 = 1 << 15;
        self.clock += 1;
        if self.clock % SWEEP == 0 {
            let clock = self.clock;
            self.entries.retain(|_, e| clock - e.last_use < SWEEP * 4);
        }
        let (mut changes, mut print) = (0, None);
        let right = (list, host.writes());
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_use = self.clock;
            let before = std::mem::replace(&mut entry.right, right);
            if before.0 == list && entry.sources.iter().all(|&(at, size, _)| host.unwritten(at, size, before.1)) {
                again(&entry.made);
                return Ok(entry.made.clone());
            }
            if entry.sources.iter().all(|&(at, size, watch)| host.unchanged(at, size, watch)) {
                entry.changes = 0;
                again(&entry.made);
                return Ok(entry.made.clone());
            }
            changes = (entry.changes + 1) % PAUSE;
            // Most of the time only something else in the same pages is different, which is quicker to find out than
            // making all of it again.
            for source in &mut entry.sources {
                renegadelog::count!("read meshes again", source.1);
                if changes < PATIENCE {
                    renegadelog::count!("watch meshes again", source.1);
                }
                source.2 = if changes < PATIENCE { host.watch(source.0, source.1) } else { None };
            }
            print = print_of(host, &mut self.scratch, entry.sources.iter().map(|s| (s.0, s.1)));
            if print == Some(entry.print) {
                entry.changes = changes;
                again(&entry.made);
                return Ok(entry.made.clone());
            }
        }
        // Before reading, so that nothing gets lost in between.
        let watched = changes < PATIENCE;
        let sources: Vec<_> = sources()
            .into_iter()
            .map(|(at, size)| (at, size, if watched { host.watch(at, size) } else { None }))
            .collect();
        let print = print.or_else(|| print_of(host, &mut self.scratch, sources.iter().map(|s| (s.0, s.1)))).unwrap_or(0);
        let mut made = make(host)?;
        if let Some(entry) = self.entries.get(&key) {
            // Something else in the same pages may have changed.
            if same(&entry.made, &made) {
                made = entry.made.clone();
                changes = 0;
                again(&made);
            }
        }
        self.entries.insert(key, Entry { made: made.clone(), sources, print, changes, last_use: self.clock, right });
        Ok(made)
    }
}

#[derive(Default)]
pub(super) struct Meshes {
    lists: Cache<[u64; 5], Arc<List>>,
    vertices: Cache<Vec<u64>, Arc<Kept>>,
}

impl ThreeD {
    /// The primitives of a draw that has no stages between vertices and pixels.
    pub(super) fn list(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool) -> Result<Arc<List>, String> {
        let kind = r[0x586] & 0xffff;
        let restart = (r[0x591] & 1 != 0 && indexed).then_some(r[0x592]);
        let make = |host: &mut dyn Host| {
            let vertices = if indexed { indices(r, host)? } else { (r[0x35d]..r[0x35d] + r[0x35e]).collect() };
            let (topology, mut list) = assemble(kind, &vertices, restart)?;
            let first = list.iter().copied().min().unwrap_or(0);
            let last = list.iter().copied().max().unwrap_or(0);
            list.iter_mut().for_each(|i| *i -= first);
            Ok(Arc::new(List { topology, indices: numbers_of(&list), first, last }))
        };
        let same = |a: &Arc<List>, b: &Arc<List>| (a.first, a.last) == (b.first, b.last) && a.indices[..] == b.indices[..];
        let again = |list: &Arc<List>| list.indices.again();
        let shape = (kind as u64) << 32 | r[0x5f6] as u64 | (indexed as u64) << 40;
        let restart = restart.map_or(0, |v| 1 << 32 | v as u64);
        if !indexed {
            let key = [shape, r[0x35d] as u64, r[0x35e] as u64, 0, 0];
            return self.meshes.lists.get(host, self.list, key, Vec::new, make, same, again);
        }
        let (at, size) = (address(r, 0x5f2), 1u64 << r[0x5f6].min(2));
        let key = [shape, at, r[0x5f7] as u64, r[0x5f8] as u64, restart];
        let source = || vec![(at + r[0x5f7] as u64 * size, (r[0x5f8] as u64 * size) as usize)];
        self.meshes.lists.get(host, self.list, key, source, make, same, again)
    }

    /// Vertices with these attributes, none of which is new for each instance.
    pub(super) fn vertices(
        &mut self, r: &Registers, host: &mut dyn Host, attributes: &[u32], numbers: Range<u32>, instance: [u32; 2],
    ) -> Result<Arc<Kept>, String> {
        if attributes.is_empty() {
            return Ok(Arc::default());
        }
        let mut key = Vec::with_capacity(attributes.len() * 3 + 1);
        key.push((numbers.start as u64) << 32 | numbers.end as u64);
        let mut sources: Vec<(u64, usize)> = Vec::new();
        for &attribute in attributes {
            let a = r[0x458 + attribute as usize];
            let buffer = (a & 0x1f) as usize;
            let array = &r[0x700 + buffer * 4..];
            let (at, limit) = (address(array, 1), address(r, 0x7c0 + buffer * 2) + 1);
            key.extend([(a as u64) << 32 | (array[0] & 0x1fff) as u64, at, limit]);
            let Some(layout) = VertexFormat::new(a >> 21 & 0x3f, a >> 27 & 7) else { continue };
            if array[0] >> 12 & 1 == 0 || a >> 6 & 1 != 0 {
                continue;
            }
            let stride = (array[0] & 0xfff) as u64;
            let start = at + numbers.start as u64 * stride;
            let end = at + (numbers.end as u64 - 1) * stride + (a >> 7 & 0x3fff) as u64 + layout.size() as u64;
            let size = end.min(limit).saturating_sub(start) as usize;
            match sources.iter_mut().find(|s| s.0 == start) {
                Some(known) => known.1 = known.1.max(size),
                None => sources.push((start, size)),
            }
        }
        sources.retain(|s| s.1 != 0);
        let make = |host: &mut dyn Host| fetch(r, host, attributes, numbers, instance).map(|data| Arc::new(data.into()));
        let same = |a: &Arc<Kept>, b: &Arc<Kept>| a[..] == b[..];
        self.meshes.vertices.get(host, self.list, key, || sources, make, same, |kept| kept.again())
    }
}
