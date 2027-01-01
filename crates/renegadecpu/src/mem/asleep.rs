// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem/asleep.rs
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

//! Pages whose real contents are elsewhere: a shader wrote them, and the renderer still has the result. Programs hardly ever
//! look at such results themselves, so bringing all of them back would be for nothing. Instead those pages sleep. Compiled
//! code cannot reach them, and whoever touches such a result calls for it first, and waits until it is there. What is next to
//! one can be used without that, only slower.
//!
//! What fetches the contents uses `read_behind` and `write_behind`, which do not call.

mod early;
mod listen;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustc_hash::FxHashMap;

use super::{Error, Fault, Memory, Perm, Space, ADDR_END, PAGE_BITS, PAGE_SIZE};
use crate::host::Access;

/// Gets a range that somebody wants to touch, and returns once memory is right there.
pub type Call = dyn Fn(u64, u64) + Send + Sync;

pub(super) struct Asleep {
    /// One bit for each page. The host only has memory for the parts that are used.
    bits: Box<[AtomicU64]>,
    call: Mutex<Option<Arc<Call>>>,
    results: Mutex<Results>,
    /// Told when one is there.
    arrived: Condvar,
}

/// Where exactly the results are, and how often something next to them was touched.
#[derive(Default)]
struct Results {
    /// Ends by starts, and how many times the contents are on their way.
    all: BTreeMap<u64, (u64, u32)>,
    longest: u64,
    early: early::Early,
    listen: listen::Listen,
    /// By page, since when.
    misses: FxHashMap<u64, (u32, Instant)>,
    /// Pages that were used too much to sleep: until when they may not, and how long that is.
    restless: FxHashMap<u64, (Instant, Duration)>,
}

impl Results {
    fn touching(&self, from: u64, to: u64) -> impl Iterator<Item = &(u64, u32)> {
        self.all.range(from.saturating_sub(self.longest).min(to)..to).map(|r| r.1).filter(move |r| from < r.0)
    }

    /// Whether all that there is comes without being called.
    fn is_coming(&self, from: u64, to: u64) -> bool {
        self.touching(from, to).all(|r| r.1 != 0)
    }

    fn touches(&self, from: u64, to: u64) -> bool {
        self.touching(from, to).next().is_some()
    }

    fn remove(&mut self, from: u64, to: u64) {
        let start = from.saturating_sub(self.longest).min(to);
        let gone: Vec<_> = self.all.range(start..to).filter(|(_, r)| from < r.0).map(|r| *r.0).collect();
        for start in gone {
            self.all.remove(&start);
            self.early.forget(start);
        }
    }

    /// How often a page was touched lately, with this time.
    fn miss(&mut self, page: u64) -> u32 {
        const TIME: Duration = Duration::from_secs(1);
        let now = Instant::now();
        let (count, since) = self.misses.entry(page).or_insert((0, now));
        if now - *since > TIME {
            (*count, *since) = (0, now);
        }
        *count += 1;
        *count
    }

    /// Whether a page is touched so often that it had better not sleep.
    fn is_busy(&mut self, page: u64, count: u32) -> bool {
        const MOST: u32 = 20_000;
        let is_busy = count > MOST;
        if is_busy {
            self.misses.remove(&page);
            // A game that loads does a lot that it never does again.
            const FIRST: Duration = Duration::from_secs(1);
            const LONGEST: Duration = Duration::from_secs(60);
            let time = self.restless.get(&page).map_or(FIRST, |r| r.1 * 2).min(LONGEST);
            self.restless.insert(page, (Instant::now() + time, time));
        }
        is_busy
    }
}

impl Default for Asleep {
    fn default() -> Asleep {
        let count = (ADDR_END >> PAGE_BITS) as usize / 64;
        let bits = Box::leak(vec![0u64; count].into_boxed_slice()) as *mut [u64] as *mut [AtomicU64];
        // SAFETY: just leaked, and both types have the same layout.
        Asleep { bits: unsafe { Box::from_raw(bits) }, call: Mutex::default(), results: Mutex::default(), arrived: Condvar::new() }
    }
}

/// The pages that have something in a range.
fn pages(addr: u64, size: u64) -> std::ops::Range<u64> {
    let end = addr.saturating_add(size).min(ADDR_END);
    addr >> PAGE_BITS..end.div_ceil(PAGE_SIZE)
}

impl Asleep {
    #[inline(always)]
    pub fn has(&self, page: u64) -> bool {
        self.bits.get(page as usize / 64).is_some_and(|word| word.load(Ordering::Acquire) >> (page % 64) & 1 != 0)
    }

    #[inline(always)]
    pub fn has_any(&self, addr: u64, size: usize) -> bool {
        if size <= PAGE_SIZE as usize {
            return size != 0 && (self.has(addr >> PAGE_BITS) || self.has(addr.wrapping_add(size as u64 - 1) >> PAGE_BITS));
        }
        self.any(addr, size as u64)
    }

    fn any(&self, addr: u64, size: u64) -> bool {
        let pages = pages(addr, size);
        let mut page = pages.start;
        while page < pages.end {
            let count = (64 - page % 64).min(pages.end - page);
            let Some(word) = self.bits.get(page as usize / 64) else { return false };
            if word.load(Ordering::Acquire) >> (page % 64) & (u64::MAX >> (64 - count)) != 0 {
                return true;
            }
            page += count;
        }
        false
    }

    /// Returns whether it was different before.
    fn set(&self, page: u64, sleeps: bool) -> bool {
        let (word, bit) = (&self.bits[page as usize / 64], 1 << (page % 64));
        let before = if sleeps { word.fetch_or(bit, Ordering::AcqRel) } else { word.fetch_and(!bit, Ordering::AcqRel) };
        (before & bit != 0) != sleeps
    }

    fn results(&self) -> MutexGuard<'_, Results> {
        self.results.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Somebody is about to touch a page that sleeps.
    #[cold]
    #[inline(never)]
    fn touched(&self, mem: &Memory, addr: u64, size: usize) {
        let end = addr.saturating_add(size as u64);
        let mut results = self.results();
        results.listen.touch(addr, end);
        let is_result = results.touches(addr, end);
        let count = if is_result { 0 } else { results.miss(addr >> PAGE_BITS) };
        if is_result {
            renegadelog::count!("results touched", size);
        } else {
            renegadelog::count!("touched next to results", size);
            let (from, to) = (addr & !(PAGE_SIZE - 1), end.next_multiple_of(PAGE_SIZE));
            // Nothing is there any more, and the program uses it a lot, which is slow as long as it sleeps. New results put
            // it to sleep again. They have to wait for the lock, so that none gets lost.
            if count > 1 && !results.has_to_sleep(from, to) {
                mem.space().wake(from, to - from);
                return;
            }
        }
        let is_busy = !is_result && results.is_busy(addr >> PAGE_BITS, count);
        if is_result && results.is_coming(addr, end) {
            // Long enough for anything that still works.
            const MOST: Duration = Duration::from_millis(250);
            let waited = self.arrived.wait_timeout_while(results, MOST, |r| r.touches(addr, end));
            if !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out() {
                return;
            }
        } else {
            drop(results);
        }
        if is_result {
            self.call(addr, size as u64);
        } else if is_busy {
            let from = addr & !(PAGE_SIZE - 1);
            self.call(from, end.next_multiple_of(PAGE_SIZE) - from);
        }
    }

    /// Has to be called without the lock of the `Space`, as the answer needs it.
    pub fn call(&self, addr: u64, size: u64) {
        let call = self.call.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(call) = call {
            call(addr, size);
        }
    }
}

impl Space {
    /// All or nothing. Not where the program could look at the same memory in another way.
    fn sleep(&mut self, addr: u64, size: u64) -> bool {
        let pages = pages(addr, size);
        let (from, to) = (pages.start << PAGE_BITS, pages.end << PAGE_BITS);
        if pages.is_empty() || self.window.is_none() || self.check_mapped(from, to).is_err() {
            return false;
        }
        let parts = self.overlapping(from, to);
        if parts.iter().any(|(start, r)| !r.perm.has(Perm::R) || !self.can_watch(*start, r, from.max(*start)..to.min(r.end))) {
            return false;
        }
        for (start, region) in &parts {
            let (from, to) = (from.max(*start), to.min(region.end));
            if !self.window.as_mut().is_some_and(|w| w.protect(from, to, Access::Nothing)) {
                self.wake(addr, size);
                return false;
            }
            for page in from >> PAGE_BITS..to >> PAGE_BITS {
                self.tables.asleep.set(page, true);
                self.tables.write.set(page, std::ptr::null_mut());
            }
        }
        true
    }

    /// Lets the program have the pages again.
    fn wake(&mut self, addr: u64, size: u64) {
        let pages = pages(addr, size);
        for (start, region) in self.overlapping(pages.start << PAGE_BITS, pages.end << PAGE_BITS) {
            let own = pages.start.max(start >> PAGE_BITS)..pages.end.min(region.end >> PAGE_BITS);
            let is_written = region.perm.has(Perm::W) && !region.perm.has(Perm::X);
            for page in own {
                if !self.tables.asleep.set(page, false) {
                    continue;
                }
                let (from, to) = (page << PAGE_BITS, (page + 1) << PAGE_BITS);
                if is_written && !self.marks.is_guarded(page) {
                    self.allow_writes(from, to, start, &region);
                } else if let Some(window) = &mut self.window {
                    window.protect(from, to, Access::Read);
                }
            }
        }
    }

    /// Hides pages again that something else made visible.
    pub(super) fn hide_sleeping(&mut self, from: u64, to: u64) {
        if !self.tables.asleep.any(from, to - from) {
            return;
        }
        for page in from >> PAGE_BITS..to >> PAGE_BITS {
            if self.tables.asleep.has(page) {
                self.tables.write.set(page, std::ptr::null_mut());
                if let Some(window) = &mut self.window {
                    window.protect(page << PAGE_BITS, (page + 1) << PAGE_BITS, Access::Nothing);
                }
            }
        }
    }
}

impl Memory {
    /// What to call when somebody touches a page that sleeps.
    pub fn set_call(&self, call: Option<Arc<Call>>) {
        *self.tables.asleep.call.lock().unwrap_or_else(PoisonError::into_inner) = call;
    }

    /// Lets the pages of a range sleep. `false` if that cannot be, and then they are as before. If the contents are on their
    /// way already, whoever needs them waits for `is_back` and does not call.
    pub fn sleep(&self, addr: u64, size: u64, is_coming: bool) -> bool {
        let asleep = &self.tables.asleep;
        // It has to be known before the page is hidden, and nobody minds if it is known for nothing.
        let mut results = asleep.results();
        let is_all = size != 0 && pages(addr, size).all(|page| asleep.has(page));
        if !results.restless.is_empty() {
            let now = Instant::now();
            if pages(addr, size).any(|page| results.restless.get(&page).is_some_and(|r| now < r.0)) {
                return false;
            }
        }
        results.longest = results.longest.max(size);
        let result = results.all.entry(addr).or_default();
        result.0 = result.0.max(addr + size);
        result.1 += is_coming as u32;
        drop(results);
        let sleeps = is_all || self.space().sleep(addr, size);
        if !sleeps {
            self.is_back(addr, size);
        }
        sleeps
    }

    /// Memory has the contents of a range again. Its pages sleep on, as they most likely are going to be needed for that.
    pub fn is_back(&self, addr: u64, size: u64) {
        let mut results = self.tables.asleep.results();
        let Some(result) = results.all.get_mut(&addr) else { return };
        result.1 = result.1.saturating_sub(1);
        if result.1 == 0 && result.0 <= addr + size {
            results.all.remove(&addr);
            results.early.forget(addr);
            self.tables.asleep.arrived.notify_all();
        }
    }

    /// Ends that for whole pages, once memory is right.
    pub fn wake(&self, addr: u64, size: u64) {
        if self.tables.asleep.any(addr, size) {
            self.space().wake(addr, size);
            let pages = pages(addr, size);
            self.tables.asleep.results().remove(pages.start << PAGE_BITS, pages.end << PAGE_BITS);
            self.tables.asleep.arrived.notify_all();
        }
    }

    /// Before the program or the kernel touches a range.
    #[inline(always)]
    pub(super) fn needs(&self, addr: u64, size: usize) {
        if self.tables.asleep.has_any(addr, size) {
            self.tables.asleep.touched(self, addr, size);
        }
    }

    /// Before something else happens to a range, such as that it goes away.
    pub(super) fn needs_all(&self, addr: u64, size: u64) -> Result<(), Error> {
        if self.tables.asleep.any(addr, size) {
            self.tables.asleep.call(addr, size);
            // Also if nobody answers.
            self.wake(addr, size);
        }
        Ok(())
    }

    /// Reads what is there, right or not.
    pub fn read_behind(&self, addr: u64, out: &mut [u8]) -> Result<(), Fault> {
        self.tables.read_bytes(addr, out)
    }

    /// Writes without waking anything, and without looking at permissions.
    pub fn write_behind(&self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        if self.tables.write_open(addr, data) {
            return Ok(());
        }
        self.space().store(addr, data, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x10_0000;

    #[test]
    fn sleeping_pages_call_before_anyone_sees_them() {
        let mem = Arc::new(Memory::new());
        mem.map(BASE, 0x8000, Perm::RW, 0).unwrap();
        if mem.window().is_none() {
            assert!(!mem.sleep(BASE, 0x1000, false));
            return;
        }
        let calls = Arc::new(AtomicU64::new(0));
        let (own, count) = (Arc::downgrade(&mem), calls.clone());
        mem.set_call(Some(Arc::new(move |addr, size| {
            let mem = own.upgrade().unwrap();
            count.fetch_add(1, Ordering::Relaxed);
            mem.write_behind(BASE + 0x1800, &[7; 0x1000]).unwrap();
            mem.wake(addr, size);
        })));
        assert!(mem.sleep(BASE + 0x1800, 0x1000, false));
        assert_eq!(mem.read(BASE + 0x1000 - 4), Ok([0u8; 4]));
        // What is next to it can be used, but not all the time.
        mem.write(BASE + 0x17fc, [5u8; 4]).unwrap();
        assert_eq!(mem.read(BASE + 0x17fc), Ok([5u8; 4]));
        mem.write(BASE + 0x3000, [1u8; 4]).unwrap();
        // What the owner does wakes nobody, and neither does a watch.
        let watch = mem.watch(BASE, 0x8000).unwrap();
        mem.write_behind(BASE + 0x1000, &[3; 8]).unwrap();
        assert!(!mem.unchanged(BASE, 0x8000, watch));
        mem.protect(BASE + 0x4000, 0x1000, Perm::R).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 0);
        assert!(mem.tables.asleep.has(BASE / PAGE_SIZE + 1) && mem.tables.write.get(BASE + 0x1000).is_null());

        assert_eq!(mem.read(BASE + 0x1ffe), Ok([7u8; 4]));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        mem.write(BASE + 0x1800, [9u8; 4]).unwrap();
        assert_eq!((calls.load(Ordering::Relaxed), mem.read(BASE + 0x1800)), (1, Ok([9u8, 9, 9, 9, 7])));

        assert!(mem.sleep(BASE + 0x1000, 0x10, false));
        for i in 0..25_000 {
            assert_eq!(mem.read(BASE + 0x1700), Ok([0u8; 4]));
            assert!(i > 19_000 || calls.load(Ordering::Relaxed) == 1);
        }
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert!(!mem.sleep(BASE + 0x1000, 0x1000, false), "it is used too much for that");
        assert!(mem.sleep(BASE + 0x5000, 0x1000, false));
        mem.is_back(BASE + 0x5000, 0x1000);
        assert_eq!(mem.read(BASE + 0x5000), Ok([0u8; 4]));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        // Nothing is there any more, so the page wakes up once it is used.
        let sleeps = || mem.tables.asleep.has((BASE + 0x5000) >> PAGE_BITS);
        assert!(sleeps());
        mem.write(BASE + 0x5010, [1u8; 4]).unwrap();
        assert!(!sleeps() && mem.sleep(BASE + 0x5000, 0x100, false) && sleeps());
        mem.write(BASE + 0x5210, [1u8; 4]).unwrap();
        assert!(sleeps(), "there is something now");
        mem.is_back(BASE + 0x5000, 0x100);
        mem.unmap(BASE, 0x8000).unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 3);
        mem.map(BASE, 0x8000, Perm::RW, 0).unwrap();
        assert_eq!(mem.read(BASE + 0x1800), Ok([0u8; 4]));
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn those_that_are_coming_are_waited_for() {
        let mem = Arc::new(Memory::new());
        mem.map(BASE, 0x4000, Perm::RW, 0).unwrap();
        if !mem.sleep(BASE + 0x10, 0x20, true) {
            return;
        }
        assert!(mem.sleep(BASE + 0x10, 0x20, true));
        mem.set_call(Some(Arc::new(|_, _| panic!("nobody has to call"))));
        let own = mem.clone();
        let reader = std::thread::spawn(move || own.read(BASE + 0x20));
        // It comes twice, and only the last one counts.
        mem.is_back(BASE + 0x10, 0x20);
        std::thread::sleep(Duration::from_millis(5));
        mem.write_behind(BASE + 0x20, &[9; 4]).unwrap();
        mem.is_back(BASE + 0x10, 0x20);
        assert_eq!(reader.join().unwrap(), Ok([9u8; 4]));
    }
}
