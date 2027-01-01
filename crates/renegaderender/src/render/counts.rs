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
use std::time::{Duration, Instant};

use super::*;

/// Counts that the host has room for. It allows no more.
const ROOM: usize = 4096;
/// Groups of draws that can be counted before the results are fetched. There is one more count after all others.
const MOST: usize = ROOM - 1;
/// Bytes of a result.
const SIZE: u64 = 8;
/// What is there for results that never come. It counts as seen, as drawing too much is better than too little.
const MISSING: u8 = 0xff;

/// The counts of some passes, or groups that ended without one.
struct Pass {
    /// The group of each count.
    groups: Vec<u64>,
    results: Option<(wgpu::Buffer, Arc<AtomicBool>)>,
    ended: Vec<u64>,
}

/// Counts whose results are not on their way yet.
#[derive(Default)]
struct Open {
    groups: Vec<u64>,
    ended: Vec<u64>,
}

#[derive(Clone)]
struct Place {
    set: wgpu::QuerySet,
    results: wgpu::Buffer,
    /// As many missing results, to start with.
    missing: wgpu::Buffer,
    /// Where nothing is drawn, see `nothing`.
    nowhere: wgpu::TextureView,
}

#[derive(Default)]
pub(super) struct Counts {
    /// Where the host counts, and a buffer that it can write the results to. All passes share them, as the host has the
    /// results of the ones before by the time that it starts over.
    place: Option<Place>,
    open: Open,
    waiting: VecDeque<Pass>,
    /// When the host was asked for news.
    asked: Option<Instant>,
    /// Groups that were seen, but may have more draws.
    seen: HashSet<u64>,
    /// Whether finished groups could be seen.
    known: HashMap<u64, bool>,
}

/// The number of the count for each draw, if it is one that is counted, from `first` on. New groups are added to `known`.
fn number(groups: impl Iterator<Item = u64>, known: &mut Vec<u64>) -> Vec<Option<u32>> {
    let start = known.len();
    let mut last = 0;
    let mut numbers = Vec::new();
    for group in groups {
        if group != 0 && group != last && known.len() < MOST {
            known.push(group);
        }
        last = group;
        let is_counted = group != 0 && known.len() > start && known.last() == Some(&group);
        numbers.push(is_counted.then(|| known.len() as u32 - 1));
    }
    numbers
}

impl GpuRenderer {
    /// What a pass needs to count its draws. `None` if none of them are counted.
    pub(super) fn count(&mut self, draws: &[Waiting]) -> Option<(wgpu::QuerySet, Vec<Option<u32>>)> {
        let wanted = draws.iter().filter(|d| d.group != 0).count();
        if wanted == 0 {
            return None;
        }
        if self.counts.open.groups.len() + wanted > MOST {
            self.fetch_counts();
        }
        let device = &self.device;
        let Place { set, .. } = self.counts.place.get_or_insert_with(|| {
            let kind = wgpu::QueryType::Occlusion;
            let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("counts"), ty: kind, count: ROOM as u32 });
            let usage = wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
            Place { set, results: count_buffer(device, MOST, usage), missing: missing(device), nowhere: nowhere(device) }
        });
        Some((set.clone(), number(draws.iter().map(|d| d.group), &mut self.counts.open.groups)))
    }

    /// Sends the results of all counts so far on their way, after the passes that they are of.
    pub(super) fn fetch_counts(&mut self) {
        let Open { groups, ended } = std::mem::take(&mut self.counts.open);
        let mut results = None;
        if let Some(Place { set, results: inside, missing, nowhere }) = self.counts.place.clone().filter(|_| !groups.is_empty()) {
            let count = groups.len() as u32;
            let outside = count_buffer(&self.device, groups.len(), wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
            let to = outside.clone();
            self.step(1, move |encoder| {
                count_nothing(encoder, &set, &nowhere);
                encoder.copy_buffer_to_buffer(&missing, 0, &inside, 0, to.size());
                encoder.resolve_query_set(&set, 0..count, &inside, 0);
                encoder.copy_buffer_to_buffer(&inside, 0, &to, 0, to.size());
            });
            let is_there = Arc::new(AtomicBool::new(false));
            let (done, mapped) = (is_there.clone(), outside.clone());
            self.after(move || mapped.slice(..).map_async(wgpu::MapMode::Read, move |_| done.store(true, Ordering::Release)));
            results = Some((outside, is_there));
        }
        if results.is_some() || !ended.is_empty() {
            self.counts.waiting.push_back(Pass { groups, results, ended });
        }
    }

    /// Remembers groups that have no more draws. Draws that the host did not take have to count as seen.
    pub(super) fn ended(&mut self, ended: Vec<u64>, left_out: Vec<u64>) {
        self.counts.seen.extend(left_out);
        if !self.counts.open.groups.is_empty() {
            self.counts.open.ended.extend(ended);
        } else if !ended.is_empty() {
            self.counts.waiting.push_back(Pass { groups: Vec::new(), results: None, ended });
        }
    }

    /// Takes the results that came since the last time.
    pub(crate) fn collect_counts(&mut self) -> Vec<(u64, bool)> {
        if self.batch.draws.is_empty() && !self.batch.ended.is_empty() {
            let ended = std::mem::take(&mut self.batch.ended);
            self.ended(ended, Vec::new());
        }
        // Results go with the picture, unless somebody waits for them before.
        const PATIENCE: Duration = Duration::from_millis(4);
        if !self.counts.open.groups.is_empty() && self.sending.sent.elapsed() >= PATIENCE {
            self.send();
        }
        // It also tells them whenever it gets work, and asking takes a while.
        const PAUSE: Duration = Duration::from_millis(3);
        let is_due = self.counts.asked.is_none_or(|a| a.elapsed() >= PAUSE);
        if is_due && self.counts.waiting.iter().any(|p| p.results.is_some()) {
            self.counts.asked = Some(Instant::now());
            self.device.poll(wgpu::Maintain::Poll);
        }
        let mut out = Vec::new();
        while let Some(pass) = self.counts.waiting.front() {
            if let Some((buffer, is_there)) = &pass.results {
                if !is_there.load(Ordering::Acquire) {
                    break;
                }
                let data = buffer.slice(..).get_mapped_range();
                let lost = data.chunks_exact(SIZE as usize).filter(|c| c.iter().all(|&b| b == MISSING)).count();
                if lost != 0 {
                    renegadelog::debug!(Gpu, "The host never counted {lost} of {} groups of draws", pass.groups.len());
                }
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

/// Some drivers only finish a count when the next one starts, and nobody waits for the results. So there is one more.
fn count_nothing(encoder: &mut wgpu::CommandEncoder, set: &wgpu::QuerySet, nowhere: &wgpu::TextureView) {
    let ops = wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store };
    let target = wgpu::RenderPassColorAttachment { view: nowhere, resolve_target: None, ops };
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("no count"),
        color_attachments: &[Some(target)],
        occlusion_query_set: Some(set),
        ..Default::default()
    });
    pass.begin_occlusion_query(MOST as u32);
    pass.end_occlusion_query();
}

/// The smallest target that there is.
fn nowhere(device: &wgpu::Device) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("nowhere"),
        size: wgpu::Extent3d::default(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    texture.create_view(&Default::default())
}

/// Results that never came.
fn missing(device: &wgpu::Device) -> wgpu::Buffer {
    let (label, size) = (Some("missing counts"), MOST as u64 * SIZE);
    let usage = wgpu::BufferUsages::COPY_SRC;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label, size, usage, mapped_at_creation: true });
    buffer.slice(..).get_mapped_range_mut().fill(MISSING);
    buffer.unmap();
    buffer
}

/// A buffer for results.
fn count_buffer(device: &wgpu::Device, count: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some("counts"), size: count as u64 * SIZE, usage, mapped_at_creation: false })
}

#[test]
fn groups_get_numbers_across_passes() {
    let mut known = Vec::new();
    assert_eq!(number([0, 5, 5, 0, 6].into_iter(), &mut known), [None, Some(0), Some(0), None, Some(1)]);
    // The same group in another pass has to be counted anew.
    assert_eq!(number([6, 0, 5].into_iter(), &mut known), [Some(2), None, Some(3)]);
    assert_eq!(known, [5, 6, 6, 5]);
    let mut full = vec![1; MOST];
    assert_eq!(number([1, 2].into_iter(), &mut full), [None, None]);
}
