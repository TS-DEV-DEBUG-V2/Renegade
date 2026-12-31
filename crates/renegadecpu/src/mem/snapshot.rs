// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem/snapshot.rs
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

//! Copies of all guest memory and of where it is mapped, to go back to later in the same run. Pages that are empty take no
//! room, and only those that really changed are written back, so that whoever watches the others keeps what they know.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::{Backing, Memory, Perm, Region, PAGE_BITS, PAGE_SIZE};

const PAGE: usize = PAGE_SIZE as usize;
/// What one thread does at a time.
const PART: u64 = 16 << 20;
/// Stands for a page of zeros.
const EMPTY: u32 = u32::MAX;

struct Kept {
    end: u64,
    perm: Perm,
    state: u32,
    offset: u64,
    /// Does not count as a user, since memory with several of them is slower to watch.
    backing: Weak<Backing>,
}

/// Where each page of a part is in its bytes.
struct Part {
    at: u64,
    pages: Vec<u32>,
    bytes: Vec<u8>,
}

pub struct Snapshot {
    regions: BTreeMap<u64, Kept>,
    parts: Vec<Part>,
}

impl Snapshot {
    /// How much room it takes.
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|p| p.bytes.len() as u64).sum()
    }
}

/// Host memory of a page, which nobody writes to meanwhile.
#[derive(Clone, Copy)]
struct Place(*mut u8);

// SAFETY: memory can be used from any thread.
unsafe impl Send for Place {}
unsafe impl Sync for Place {}

impl Place {
    fn page(&self, i: usize) -> &[u8] {
        // SAFETY: whoever made it knows that its region has this page, and guests stand still.
        unsafe { std::slice::from_raw_parts(self.0.add(i * PAGE), PAGE) }
    }
}

fn is_empty(page: &[u8]) -> bool {
    // SAFETY: any bytes are numbers.
    let (start, words, end) = unsafe { page.align_to::<u128>() };
    start.iter().chain(end).all(|&b| b == 0) && words.chunks(16).all(|w| w.iter().fold(0, |all, w| all | w) == 0)
}

/// Does something for each of a list on several threads, and gives the results in the same order.
fn each<T: Sync, R: Send>(list: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    const MOST_THREADS: usize = 8;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MOST_THREADS);
    let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::with_capacity(list.len())));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((i, one)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, list.get(i)?))) {
                    let result = work(one);
                    done.lock().unwrap_or_else(PoisonError::into_inner).push((i, result));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_unstable_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// Cuts a region into parts, with where each of them is.
fn parts(start: u64, region: &Region) -> impl Iterator<Item = (u64, usize, Place)> + '_ {
    (start..region.end).step_by(PART as usize).map(move |at| {
        let pages = ((region.end - at).min(PART) >> PAGE_BITS) as usize;
        // SAFETY: the backing covers the whole region.
        (at, pages, Place(unsafe { region.backing.ptr.add((region.offset + at - start) as usize) }))
    })
}

impl Memory {
    /// Keeps everything. The program has to stand still, and the GPU too.
    pub fn snapshot(&self) -> Snapshot {
        self.settle();
        let space = self.space();
        let all: Vec<_> = space.regions.iter().flat_map(|(&start, region)| parts(start, region)).collect();
        let parts = each(&all, |&(at, count, place)| {
            let (mut pages, mut bytes) = (Vec::with_capacity(count), Vec::new());
            for page in (0..count).map(|i| place.page(i)) {
                pages.push(if is_empty(page) { EMPTY } else { (bytes.len() / PAGE) as u32 });
                if pages.last() != Some(&EMPTY) {
                    bytes.extend_from_slice(page);
                }
            }
            bytes.shrink_to_fit();
            Part { at, pages, bytes }
        });
        let kept = |r: &Region| Kept { end: r.end, perm: r.perm, state: r.state, offset: r.offset, backing: Arc::downgrade(&r.backing) };
        Snapshot { regions: space.regions.iter().map(|(&start, r)| (start, kept(r))).collect(), parts }
    }

    /// Goes back to how everything was, under the same conditions. Returns how many pages were different.
    pub fn go_back(&self, to: &Snapshot) -> usize {
        self.settle();
        self.map_again(to);
        let mut space = self.space();
        let find = |at: u64| {
            let (&start, region) = space.regions.range(..=at).next_back()?;
            // SAFETY: the backing covers the whole region.
            Some(Place(unsafe { region.backing.ptr.add((region.offset + at - start) as usize) }))
        };
        let all: Vec<(&Part, Place)> = to.parts.iter().filter_map(|part| Some((part, find(part.at)?))).collect();
        const NOTHING: &[u8] = &[0; PAGE];
        let content = |part: &'_ Part, i: usize| match part.pages[i] {
            EMPTY => NOTHING.as_ptr(),
            page => part.bytes[page as usize * PAGE..][..PAGE].as_ptr(),
        };
        let differ = each(&all, |&(part, place)| {
            let mut runs: Vec<Range<usize>> = Vec::new();
            for i in 0..part.pages.len() {
                let page = place.page(i);
                let is_same = match part.pages[i] {
                    EMPTY => is_empty(page),
                    kept => page == &part.bytes[kept as usize * PAGE..][..PAGE],
                };
                match runs.last_mut() {
                    _ if is_same => {}
                    Some(run) if run.end == i => run.end += 1,
                    _ => runs.push(i..i + 1),
                }
            }
            runs
        });
        let (mut count, mut is_code) = (0, false);
        for ((part, place), runs) in all.iter().zip(differ) {
            for run in runs {
                let from = part.at + ((run.start as u64) << PAGE_BITS);
                space.touch(from, part.at + ((run.end as u64) << PAGE_BITS));
                is_code |= space.query(from).perm.has(Perm::X);
                count += run.len();
                for i in run {
                    // SAFETY: both are whole pages, and one is guest memory that nobody uses now.
                    unsafe { std::ptr::copy_nonoverlapping(content(part, i), place.0.add(i * PAGE), PAGE) };
                }
            }
        }
        space.code_changes(is_code);
        count
    }

    /// Gets everything that is still on its way to memory.
    fn settle(&self) {
        let ranges: Vec<(u64, u64)> = self.space().regions.iter().map(|(&start, r)| (start, r.end - start)).collect();
        for (start, size) in ranges {
            let _ = self.needs_all(start, size);
        }
    }

    /// Makes the mappings what they were. Most are the same, and nothing happens to those.
    fn map_again(&self, to: &Snapshot) {
        let mut space = self.space();
        let is_same = |start: &u64, r: &Region| {
            let kept = to.regions.get(start).map(|k| (k.end, k.perm, k.state, k.offset, k.backing.as_ptr()));
            kept == Some((r.end, r.perm, r.state, r.offset, Arc::as_ptr(&r.backing)))
        };
        let gone: Vec<(u64, u64)> = space.regions.iter().filter(|(start, r)| !is_same(start, r)).map(|(&s, r)| (s, r.end - s)).collect();
        for (start, size) in gone {
            // It is mapped, as nobody else has the space now.
            let _ = space.unmap(start, size);
        }
        // Memory that is gone is made anew, and is still the same at all its addresses.
        let mut sizes: BTreeMap<*const Backing, u64> = BTreeMap::new();
        for (start, kept) in &to.regions {
            let size = sizes.entry(kept.backing.as_ptr()).or_default();
            *size = (*size).max(kept.offset + (kept.end - start));
        }
        let mut new: BTreeMap<*const Backing, Arc<Backing>> = BTreeMap::new();
        for (&start, kept) in &to.regions {
            if space.regions.contains_key(&start) {
                continue;
            }
            let id = kept.backing.as_ptr();
            let make = || kept.backing.upgrade().unwrap_or_else(|| Arc::new(Backing::new(sizes[&id])));
            let backing = new.entry(id).or_insert_with(make).clone();
            space.insert(start, Region { end: kept.end, perm: kept.perm, state: kept.state, backing, offset: kept.offset });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x10_0000;

    #[test]
    fn everything_comes_back() {
        for mem in [Memory::new(), Memory::without_window()] {
            mem.map(BASE, 0x1_0000, Perm::RW, 5).unwrap();
            mem.map(BASE + 0x2_0000, 0x2000, Perm::RW, 5).unwrap();
            mem.alias(BASE + 0x4_0000, BASE + 0x2_0000, 0x2000, Perm::RW, 6).unwrap();
            mem.write(BASE + 0x1008, [7u8; 4]).unwrap();
            mem.write(BASE + 0x2_0000, [8u8; 4]).unwrap();
            mem.protect(BASE + 0x8000, 0x1000, Perm::R).unwrap();
            let kept = mem.snapshot();
            assert_eq!(kept.size(), 3 * PAGE_SIZE);
            let untouched = mem.watch(BASE + 0x1000, 0x1000).unwrap();
            let touched = mem.watch(BASE + 0x5000, 0x1000).unwrap();

            mem.write(BASE + 0x5000, [1u8; 4]).unwrap();
            mem.protect(BASE + 0x8000, 0x1000, Perm::RW).unwrap();
            mem.unmap(BASE + 0x4_0000, 0x2000).unwrap();
            mem.unmap(BASE + 0x2_0000, 0x2000).unwrap();
            mem.map(BASE + 0x2_1000, 0x4000, Perm::RW, 1).unwrap();
            assert!(mem.go_back(&kept) >= 1);

            assert_eq!((mem.read(BASE + 0x1008), mem.read(BASE + 0x5000)), (Ok([7u8; 4]), Ok([0u8; 4])));
            assert!(mem.unchanged(BASE + 0x1000, 0x1000, untouched) && !mem.unchanged(BASE + 0x5000, 0x1000, touched));
            assert!(mem.write(BASE + 0x8000, [1u8]).is_err() && !mem.query(BASE + 0x2_2000).mapped);
            assert_eq!(mem.read(BASE + 0x4_0000), Ok([8u8; 4]));
            mem.write(BASE + 0x4_1000, [3u8]).unwrap();
            assert_eq!(mem.read(BASE + 0x2_1000), Ok([3u8]), "it still is the same memory");
            assert_eq!(mem.go_back(&kept), 2, "both addresses of one page");
        }
    }

    #[test]
    fn parts_keep_their_places() {
        let mem = Memory::new();
        let size = PART + 0x3000;
        mem.map(BASE, size, Perm::RW, 0).unwrap();
        let places = [0, 0x7000, PART - 0x1000, PART, size - 0x1000];
        for (i, at) in places.iter().enumerate() {
            mem.write(BASE + at, [i as u8 + 1]).unwrap();
        }
        let kept = mem.snapshot();
        mem.write_bytes(BASE, &vec![0xee; size as usize]).unwrap();
        assert_eq!(mem.go_back(&kept), (size / PAGE_SIZE) as usize);
        for (i, at) in places.iter().enumerate() {
            assert_eq!(mem.read(BASE + at), Ok([i as u8 + 1, 0]));
        }
        assert_eq!((mem.read(BASE + 0x1000), mem.go_back(&kept)), (Ok([0u8]), 0));
    }
}
