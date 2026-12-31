// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/counts.rs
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

//! Which groups of draws can be seen. The host counts that while it draws, and the results come some time later.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// Groups of draws in one pass that can be counted. The host allows no more.
const MOST: usize = 4096;
/// Bytes of a result.
const SIZE: u64 = 8;

/// The counts of a pass, or groups that ended without one.
struct Pass {
    /// The group of each count.
    groups: Vec<u64>,
    results: Option<(wgpu::Buffer, Arc<AtomicBool>)>,
    ended: Vec<u64>,
}

#[derive(Default)]
pub(super) struct Counts {
    waiting: VecDeque<Pass>,
    /// Groups that were seen, but may have more draws.
    seen: HashSet<u64>,
    /// Whether finished groups could be seen.
    known: HashMap<u64, bool>,
}

/// What is needed to count in a pass.
pub(super) struct Counting {
    pub set: wgpu::QuerySet,
    groups: Vec<u64>,
}

impl Counting {
    /// The number of the count for each draw, if it is one that is counted.
    pub fn new(device: &wgpu::Device, groups: impl Iterator<Item = u64>) -> Option<(Counting, Vec<Option<u32>>)> {
        let mut known: Vec<u64> = Vec::new();
        let mut last = 0;
        let mut numbers = Vec::new();
        for group in groups {
            if group != 0 && group != last && known.len() < MOST {
                known.push(group);
            }
            last = group;
            numbers.push((group != 0 && known.last() == Some(&group)).then(|| known.len() as u32 - 1));
        }
        if known.is_empty() {
            return None;
        }
        let set = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("counts"),
            ty: wgpu::QueryType::Occlusion,
            count: known.len() as u32,
        });
        Some((Counting { set, groups: known }, numbers))
    }
}

impl GpuRenderer {
    /// A buffer that results can be read from.
    pub(super) fn count_buffer(&self, counting: &Counting) -> wgpu::Buffer {
        self.count_buffer_for(counting, wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST)
    }

    fn count_buffer_for(&self, counting: &Counting, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let size = counting.groups.len() as u64 * SIZE;
        self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("counts"), size, usage, mapped_at_creation: false })
    }

    /// What makes the results of a pass ready to be read there, as the last part of its commands.
    pub(super) fn resolve(&self, counting: &Counting, outside: wgpu::Buffer) -> impl FnOnce(&mut wgpu::CommandEncoder) + Send + use<> {
        let inside = self.count_buffer_for(counting, wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let (set, count) = (counting.set.clone(), counting.groups.len() as u32);
        move |encoder| {
            encoder.resolve_query_set(&set, 0..count, &inside, 0);
            encoder.copy_buffer_to_buffer(&inside, 0, &outside, 0, outside.size());
        }
    }

    /// Remembers a pass that is about to be sent. Draws that the host did not take have to count as seen.
    pub(super) fn sent(&mut self, counting: Option<(Counting, wgpu::Buffer)>, ended: Vec<u64>, left_out: Vec<u64>) {
        self.counts.seen.extend(left_out);
        if counting.is_none() && ended.is_empty() {
            return;
        }
        let (groups, results) = match counting {
            None => (Vec::new(), None),
            Some((counting, buffer)) => {
                let is_there = Arc::new(AtomicBool::new(false));
                let done = is_there.clone();
                let mapped = buffer.clone();
                self.after(move || mapped.slice(..).map_async(wgpu::MapMode::Read, move |_| done.store(true, Ordering::Release)));
                (counting.groups, Some((buffer, is_there)))
            }
        };
        self.counts.waiting.push_back(Pass { groups, results, ended });
    }

    /// Takes the results that came since the last time.
    pub(crate) fn collect_counts(&mut self) -> Vec<(u64, bool)> {
        if self.batch.draws.is_empty() && !self.batch.ended.is_empty() {
            let ended = std::mem::take(&mut self.batch.ended);
            self.sent(None, ended, Vec::new());
        }
        if self.counts.waiting.iter().any(|p| p.results.is_some()) {
            self.device.poll(wgpu::Maintain::Poll);
        }
        let mut out = Vec::new();
        while let Some(pass) = self.counts.waiting.front() {
            if let Some((buffer, is_there)) = &pass.results {
                if !is_there.load(Ordering::Acquire) {
                    break;
                }
                let data = buffer.slice(..).get_mapped_range();
                let counts = data.chunks_exact(SIZE as usize).map(|c| c.iter().any(|&b| b != 0));
                let seen = pass.groups.iter().zip(counts).filter(|(_, seen)| *seen).map(|(group, _)| *group);
                self.counts.seen.extend(seen);
            }
            for group in &pass.ended {
                out.push((*group, self.counts.seen.remove(group)));
            }
            self.counts.waiting.pop_front();
        }
        out
    }

    pub(super) fn is_group_seen(&mut self, group: u64) -> Option<bool> {
        let new = self.collect_counts();
        self.counts.known.extend(new);
        self.counts.known.remove(&group)
    }
}
