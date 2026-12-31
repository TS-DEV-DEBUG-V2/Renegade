// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem.rs
//   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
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

//! Guest address space: a 39-bit space of 4 KiB pages.
//!
//! Regions hold the bookkeeping. Two page tables, one for reads and one for writes, hold host pointers so that an
//! access is two loads and a test, which a JIT can inline. A null entry sends the access down the slow path.
//! Where the host can, a window also shows all memory at its guest addresses, for compiled code.
//! Executable pages are never in the write table, so that writes to code are always noticed.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::host::{Access, Backing, Window};

mod asleep;
mod marks;
pub mod snapshot;
mod stamps;
mod whole;

pub use whole::Memory;

pub const ADDR_BITS: u32 = 39;
pub const PAGE_BITS: u32 = 12;
pub const PAGE_SIZE: u64 = 1 << PAGE_BITS;
/// Each second-level table covers 2 MiB.
pub const L2_BITS: u32 = 9;
const L2_LEN: usize = 1 << L2_BITS;
const L1_LEN: usize = 1 << (ADDR_BITS - PAGE_BITS - L2_BITS);
const ADDR_END: u64 = 1 << ADDR_BITS;

type L2 = [AtomicPtr<u8>; L2_LEN];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Perm(pub u8);

impl Perm {
    pub const NONE: Perm = Perm(0);
    pub const R: Perm = Perm(1);
    pub const W: Perm = Perm(2);
    pub const X: Perm = Perm(4);
    pub const RW: Perm = Perm(3);
    pub const RX: Perm = Perm(5);

    pub fn has(self, other: Perm) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// Not page aligned, empty, or outside the address space.
    BadRange,
    AlreadyMapped,
    NotMapped,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fault {
    pub addr: u64,
    pub write: bool,
}

/// Memory that is not tied to an address, for shared and transfer memory.
#[derive(Clone)]
pub struct Shared {
    /// Host memory, where in it, and how much. Guests can share what they got in several steps.
    parts: Vec<(Arc<Backing>, u64, u64)>,
    size: u64,
}

impl Shared {
    pub fn new(size: u64) -> Shared {
        let size = size.max(1).next_multiple_of(PAGE_SIZE);
        Shared { parts: vec![(Arc::new(Backing::new(size)), 0, size)], size }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Calls `each` with the host's address, position and length of every piece of a range.
    fn walk(&self, at: usize, len: usize, mut each: impl FnMut(*mut u8, usize, usize)) {
        assert!(at.checked_add(len).is_some_and(|end| end <= self.size as usize));
        let (mut start, mut done) = (0, 0);
        for (backing, offset, size) in &self.parts {
            let end = start + *size as usize;
            let from = at + done;
            if done < len && from < end {
                let count = (end - from).min(len - done);
                // SAFETY: the part lies inside of its backing.
                each(unsafe { backing.ptr.add(*offset as usize + from - start) }, done, count);
                done += count;
            }
            start = end;
        }
    }

    pub fn read(&self, at: usize, out: &mut [u8]) {
        self.walk(at, out.len(), |from, done, count| {
            // SAFETY: `walk` checked it, and guests expect that others write at the same time.
            unsafe { std::ptr::copy_nonoverlapping(from, out[done..].as_mut_ptr(), count) }
        });
    }

    pub fn write(&self, at: usize, data: &[u8]) {
        self.walk(at, data.len(), |to, done, count| {
            // SAFETY: `walk` checked it, and guests expect that others write at the same time.
            unsafe { std::ptr::copy_nonoverlapping(data[done..].as_ptr(), to, count) }
        });
    }
}

#[derive(Clone)]
struct Region {
    end: u64,
    perm: Perm,
    /// Horizon memory state, opaque here.
    state: u32,
    backing: Arc<Backing>,
    offset: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RegionInfo {
    pub start: u64,
    pub end: u64,
    pub perm: Perm,
    pub state: u32,
    pub mapped: bool,
}

struct PageTable {
    l1: Box<[AtomicPtr<L2>]>,
    /// Shared by every 2 MiB range with nothing mapped, so lookups never test the first level.
    empty: *mut L2,
}

// SAFETY: tables stay until the end once they are made, and only change as a whole entry at a time.
unsafe impl Send for PageTable {}
unsafe impl Sync for PageTable {}

fn table() -> *mut L2 {
    Box::into_raw(Box::new([const { AtomicPtr::new(std::ptr::null_mut()) }; L2_LEN]))
}

impl PageTable {
    fn new() -> PageTable {
        let empty = table();
        PageTable { l1: (0..L1_LEN).map(|_| AtomicPtr::new(empty)).collect(), empty }
    }

    /// Only for whoever has the `Space`.
    fn set(&self, page: u64, ptr: *mut u8) {
        let slot = &self.l1[(page >> L2_BITS) as usize];
        if slot.load(Ordering::Relaxed) == self.empty {
            if ptr.is_null() {
                return;
            }
            slot.store(table(), Ordering::Release);
        }
        // SAFETY: a non-empty slot owns a live table, and the index is masked to its length.
        unsafe { (&*slot.load(Ordering::Relaxed))[page as usize & (L2_LEN - 1)].store(ptr, Ordering::Release) }
    }

    #[inline(always)]
    fn get(&self, addr: u64) -> *mut u8 {
        if addr >= ADDR_END {
            return std::ptr::null_mut();
        }
        let page = addr >> PAGE_BITS;
        // SAFETY: every slot points to a live table, and the index is masked to its length.
        unsafe { (&*self.l1[(page >> L2_BITS) as usize].load(Ordering::Acquire))[page as usize & (L2_LEN - 1)].load(Ordering::Acquire) }
    }

    fn start(&self) -> *const u8 {
        self.l1.as_ptr().cast()
    }
}

impl Drop for PageTable {
    fn drop(&mut self) {
        for table in self.l1.iter().map(|t| t.load(Ordering::Relaxed)).filter(|&t| t != self.empty) {
            // SAFETY: made by Box::into_raw in `set` and owned by one slot.
            drop(unsafe { Box::from_raw(table) });
        }
        // SAFETY: made by Box::into_raw in `new`.
        drop(unsafe { Box::from_raw(self.empty) });
    }
}

/// What several threads look at without waiting for each other.
struct Tables {
    read: PageTable,
    write: PageTable,
    code_version: AtomicU64,
    /// When pages changed that somebody watches.
    stamps: Arc<stamps::Stamps>,
    /// Pages that nobody may touch before their contents are back.
    asleep: asleep::Asleep,
}

impl Tables {
    /// Writes to pages that nobody watches and where no code is. `false` if it did nothing, as not all of them are such.
    fn write_open(&self, addr: u64, data: &[u8]) -> bool {
        let page = |at: u64| self.write.get(at);
        let end = addr.wrapping_add(data.len() as u64);
        let starts = || std::iter::successors(Some(addr), |at| Some((at & !(PAGE_SIZE - 1)) + PAGE_SIZE)).take_while(|&at| at < end);
        if end < addr || !starts().all(|at| !page(at).is_null()) {
            return false;
        }
        let mut done = 0;
        for at in starts() {
            let offset = (at & (PAGE_SIZE - 1)) as usize;
            let len = (PAGE_SIZE as usize - offset).min(data.len() - done);
            // Somebody may have started to watch it just now.
            let to = page(at);
            if to.is_null() {
                return false;
            }
            // SAFETY: `len` stays inside both the page and `data`, and guest pages never overlap host buffers.
            unsafe { std::ptr::copy_nonoverlapping(data[done..].as_ptr(), to.add(offset), len) };
            done += len;
        }
        true
    }

    fn read_bytes(&self, addr: u64, out: &mut [u8]) -> Result<(), Fault> {
        let mut done = 0;
        while done < out.len() {
            let at = addr.wrapping_add(done as u64);
            let page = self.read.get(at);
            if page.is_null() {
                return Err(Fault { addr: at, write: false });
            }
            let offset = (at & (PAGE_SIZE - 1)) as usize;
            let len = (PAGE_SIZE as usize - offset).min(out.len() - done);
            // SAFETY: `len` stays inside both the page and `out`, and guest pages never overlap host buffers.
            unsafe { std::ptr::copy_nonoverlapping(page.add(offset), out[done..].as_mut_ptr(), len) };
            done += len;
        }
        Ok(())
    }
}

/// What is mapped where, for one thread at a time.
struct Space {
    tables: Arc<Tables>,
    regions: BTreeMap<u64, Region>,
    window: Option<Window>,
    /// Pages where the next write takes the slow path, because someone wants to know about it.
    marks: marks::Marks,
    /// Memory that was taken away, and when.
    leaving: Vec<(Instant, Arc<Backing>)>,
}

impl Space {
    fn new() -> Space {
        /// Accesses that start inside the address space may end past it.
        const MARGIN: u64 = 0x1_0000;
        let stamps = Arc::<stamps::Stamps>::default();
        let code_version = AtomicU64::new(0);
        let tables = Tables { read: PageTable::new(), write: PageTable::new(), code_version, stamps: stamps.clone(), asleep: Default::default() };
        Space {
            tables: Arc::new(tables),
            regions: BTreeMap::new(),
            window: Window::new(ADDR_END + MARGIN),
            marks: marks::Marks::with(stamps),
            leaving: Vec::new(),
        }
    }

    fn without_window() -> Space {
        Space { window: None, ..Space::new() }
    }

    /// Has to come after the change, so that nobody takes what was there before for the new code.
    fn code_changes(&self, does: bool) {
        if does {
            self.tables.code_version.fetch_add(1, Ordering::Release);
        }
    }

    /// Gives memory back to the host that nobody can still be using.
    fn let_go(&mut self) {
        const LONG: Duration = Duration::from_secs(1);
        self.leaving.retain(|(since, _)| since.elapsed() < LONG);
    }

    /// Where the host has bytes that the guest may write, which do not cross a page. Ends all watches of them.
    fn writable(&mut self, addr: u64, bytes: u64) -> Result<*mut u8, Fault> {
        let region = self.regions.range(..=addr).next_back().filter(|(_, r)| addr < r.end && r.perm.has(Perm::W));
        let Some((&start, region)) = region else { return Err(Fault { addr, write: true }) };
        // SAFETY: the backing covers the whole region.
        let at = unsafe { region.backing.ptr.add((region.offset + addr - start) as usize) };
        let is_code = region.perm.has(Perm::X);
        self.touch(addr, addr + bytes);
        self.code_changes(is_code);
        Ok(at)
    }

    /// Maps zeroed memory.
    fn map(&mut self, addr: u64, size: u64, perm: Perm, state: u32) -> Result<(), Error> {
        let end = check_range(addr, size)?;
        self.check_free(addr, end)?;
        self.let_go();
        self.insert(addr, Region { end, perm, state, backing: Arc::new(Backing::new(size)), offset: 0 });
        Ok(())
    }

    /// Maps `dst` to the same host memory as `src`.
    fn alias(&mut self, dst: u64, src: u64, size: u64, perm: Perm, state: u32) -> Result<(), Error> {
        let dst_end = check_range(dst, size)?;
        let src_end = check_range(src, size)?;
        self.check_free(dst, dst_end)?;
        self.check_mapped(src, src_end)?;
        self.touch(src, src_end);
        for (start, region) in self.overlapping(src, src_end) {
            let from = start.max(src);
            let to = region.end.min(src_end);
            let offset = region.offset + (from - start);
            self.insert(dst + (from - src), Region { end: dst + (to - src), perm, state, backing: region.backing, offset });
        }
        Ok(())
    }

    fn map_shared(&mut self, addr: u64, shared: &Shared, perm: Perm, state: u32) -> Result<(), Error> {
        let end = check_range(addr, shared.size)?;
        self.check_free(addr, end)?;
        let mut at = addr;
        for (backing, offset, size) in &shared.parts {
            self.insert(at, Region { end: at + size, perm, state, backing: backing.clone(), offset: *offset });
            at += size;
        }
        Ok(())
    }

    fn share(&self, addr: u64, size: u64) -> Result<Shared, Error> {
        let end = check_range(addr, size)?;
        self.check_mapped(addr, end)?;
        let parts = self.overlapping(addr, end).into_iter().map(|(start, region)| {
            let (from, to) = (start.max(addr), region.end.min(end));
            (region.backing.clone(), region.offset + (from - start), to - from)
        });
        Ok(Shared { parts: parts.collect(), size })
    }

    fn unmap(&mut self, addr: u64, size: u64) -> Result<(), Error> {
        let end = check_range(addr, size)?;
        self.check_mapped(addr, end)?;
        self.split(addr);
        self.split(end);
        self.touch(addr, end);
        self.let_go();
        let mut is_code = false;
        for (start, region) in self.overlapping(addr, end) {
            is_code |= region.perm.has(Perm::X);
            self.regions.remove(&start);
            if let Some(window) = &mut self.window {
                window.hide(start);
            }
            for page in start >> PAGE_BITS..region.end >> PAGE_BITS {
                self.tables.read.set(page, std::ptr::null_mut());
                self.tables.write.set(page, std::ptr::null_mut());
            }
            self.leaving.push((Instant::now(), region.backing));
        }
        self.code_changes(is_code);
        Ok(())
    }

    fn protect(&mut self, addr: u64, size: u64, perm: Perm) -> Result<(), Error> {
        let end = check_range(addr, size)?;
        self.check_mapped(addr, end)?;
        self.split(addr);
        self.split(end);
        let mut is_code = false;
        for (start, mut region) in self.overlapping(addr, end) {
            is_code |= region.perm.has(Perm::X);
            region.perm = perm;
            self.insert(start, region);
        }
        self.code_changes(is_code);
        Ok(())
    }

    fn set_state(&mut self, addr: u64, size: u64, state: u32) -> Result<(), Error> {
        let end = check_range(addr, size)?;
        self.check_mapped(addr, end)?;
        self.split(addr);
        self.split(end);
        for (_, region) in self.regions.range_mut(addr..end) {
            region.state = state;
        }
        Ok(())
    }

    /// The region holding `addr`, or the unmapped gap around it.
    fn query(&self, addr: u64) -> RegionInfo {
        let before = self.regions.range(..=addr).next_back();
        if let Some((&start, r)) = before.filter(|(_, r)| addr < r.end) {
            return RegionInfo { start, end: r.end, perm: r.perm, state: r.state, mapped: true };
        }
        let start = before.map_or(0, |(_, r)| r.end);
        let end = self.regions.range(addr..).next().map_or(ADDR_END.max(addr), |(&s, _)| s);
        RegionInfo { start, end, perm: Perm::NONE, state: 0, mapped: false }
    }

    /// Everything that the guest can run, with its addresses in order.
    fn each_code(&self, mut f: impl FnMut(u64, &[u8])) {
        let mut data = Vec::new();
        for (&start, region) in self.regions.iter().filter(|(_, r)| r.perm.has(Perm::X)) {
            data.resize((region.end - start) as usize, 0);
            if self.tables.read_bytes(start, &mut data).is_ok() {
                f(start, &data);
            }
        }
    }

    fn store(&mut self, addr: u64, data: &[u8], check: bool) -> Result<(), Fault> {
        let mut chunks = Vec::new();
        let mut is_code = false;
        let mut done = 0;
        while done < data.len() {
            let at = addr.wrapping_add(done as u64);
            let region = self.regions.range(..=at).next_back().filter(|(_, r)| at < r.end);
            let Some((&start, r)) = region.filter(|(_, r)| !check || r.perm.has(Perm::W)) else {
                return Err(Fault { addr: at, write: true });
            };
            let len = ((r.end - at) as usize).min(data.len() - done);
            is_code |= r.perm.has(Perm::X);
            // SAFETY: the backing covers the whole region and `at` is inside it.
            chunks.push((unsafe { r.backing.ptr.add((r.offset + at - start) as usize) }, done, len));
            done += len;
        }
        self.touch(addr, addr + data.len() as u64);
        for (ptr, from, len) in chunks {
            // SAFETY: `len` was limited to the region and to `data`.
            unsafe { std::ptr::copy_nonoverlapping(data[from..].as_ptr(), ptr, len) };
        }
        self.code_changes(is_code);
        Ok(())
    }

    /// Starts to notice writes to a range, and gives the number of the watch. It stays the same until someone writes.
    /// `None` if that is not possible there.
    fn watch(&mut self, addr: u64, size: u64) -> Option<u64> {
        let end = addr.checked_add(size).filter(|&end| size != 0 && end <= ADDR_END)?;
        let (from, to) = (addr & !(PAGE_SIZE - 1), end.next_multiple_of(PAGE_SIZE));
        // Programs get their memory in many pieces, and what they put there does not care.
        self.check_mapped(from, to).ok()?;
        let pieces = self.overlapping(from, to);
        if pieces.iter().any(|(start, region)| !self.can_watch(*start, region, from.max(*start)..to.min(region.end))) {
            return None;
        }
        if !pieces.iter().all(|(start, region)| self.guard(region.perm, from.max(*start), to.min(region.end))) {
            return None;
        }
        Some(self.marks.now())
    }

    /// Whether every write to part of a region would show. The region is a copy of the one that is mapped.
    fn can_watch(&self, start: u64, region: &Region, part: std::ops::Range<u64>) -> bool {
        /// The region that is mapped, and its copy.
        const ONLY_HERE: usize = 2;
        if region.perm.has(Perm::X) {
            return false;
        }
        if Arc::strong_count(&region.backing) <= ONLY_HERE {
            return true;
        }
        // The same memory at another address could change without a sign here.
        let (offset, backing) = (region.offset + (part.start - start), Arc::as_ptr(&region.backing));
        let is_shared = self.regions.iter().any(|(&s, r)| {
            let overlaps = r.offset < offset + (part.end - part.start) && offset < r.offset + (r.end - s);
            s != start && Arc::as_ptr(&r.backing) == backing && overlaps
        });
        !is_shared
    }

    /// Makes the next write to each of these pages take the slow path. They are all in one region.
    fn guard(&mut self, perm: Perm, from: u64, to: u64) -> bool {
        if perm.has(Perm::W) {
            // Whole runs of pages at once, since the host is slow at this.
            let mut at = from;
            while at < to {
                let guarded = |at: u64| self.marks.is_guarded(at >> PAGE_BITS);
                let mut next = at + PAGE_SIZE;
                if !guarded(at) {
                    while next < to && !guarded(next) {
                        next += PAGE_SIZE;
                    }
                    if self.window.as_mut().is_some_and(|w| !w.protect(at, next, Access::Read)) {
                        return false;
                    }
                    for page in at >> PAGE_BITS..next >> PAGE_BITS {
                        self.tables.write.set(page, std::ptr::null_mut());
                    }
                    self.marks.guard(at >> PAGE_BITS..next >> PAGE_BITS);
                    self.hide_sleeping(at, next);
                }
                at = next;
            }
        } else {
            self.marks.guard(from >> PAGE_BITS..to >> PAGE_BITS);
        }
        true
    }

    /// Ends all watches of the pages in a range.
    fn touch(&mut self, start: u64, end: u64) {
        let hit = self.marks.take(start >> PAGE_BITS..end.div_ceil(PAGE_SIZE));
        for run in hit.chunk_by(|a, b| a + 1 == *b) {
            let (from, to) = (run[0] << PAGE_BITS, (run[run.len() - 1] + 1) << PAGE_BITS);
            for (start, region) in self.overlapping(from, to) {
                if region.perm.has(Perm::W) && !region.perm.has(Perm::X) {
                    let (from, to) = (from.max(start), to.min(region.end));
                    self.allow_writes(from, to, start, &region);
                }
            }
        }
    }

    fn allow_writes(&mut self, from: u64, to: u64, start: u64, region: &Region) {
        for page in from >> PAGE_BITS..to >> PAGE_BITS {
            let offset = region.offset + (page << PAGE_BITS) - start;
            // SAFETY: the backing covers the whole region.
            self.tables.write.set(page, unsafe { region.backing.ptr.add(offset as usize) });
        }
        if let Some(window) = &mut self.window {
            // If this fails, writes just keep taking the slow path.
            window.protect(from, to, Access::Write);
        }
        self.hide_sleeping(from, to);
    }

    fn insert(&mut self, start: u64, region: Region) {
        self.touch(start, region.end);
        for page in start >> PAGE_BITS..region.end >> PAGE_BITS {
            let offset = region.offset + (page << PAGE_BITS) - start;
            // SAFETY: the backing covers the whole region.
            let ptr = unsafe { region.backing.ptr.add(offset as usize) };
            let readable = region.perm.has(Perm::R);
            let writable = region.perm.has(Perm::W) && !region.perm.has(Perm::X);
            self.tables.read.set(page, if readable { ptr } else { std::ptr::null_mut() });
            self.tables.write.set(page, if writable { ptr } else { std::ptr::null_mut() });
        }
        self.show(start, &region);
        self.regions.insert(start, region);
    }

    /// Puts a region in the window, in place of one with the same start.
    fn show(&mut self, start: u64, region: &Region) {
        let Some(window) = &mut self.window else { return };
        window.hide(start);
        if region.perm.has(Perm::R) {
            let writable = region.perm.has(Perm::W) && !region.perm.has(Perm::X);
            window.show(start, region.end, &region.backing, region.offset, writable);
        }
        self.hide_sleeping(start, region.end);
    }

    fn overlapping(&self, start: u64, end: u64) -> Vec<(u64, Region)> {
        let first = self.regions.range(..=start).next_back().map_or(start, |(&s, _)| s);
        self.regions.range(first..end).filter(|(_, r)| r.end > start).map(|(&s, r)| (s, r.clone())).collect()
    }

    fn check_free(&self, start: u64, end: u64) -> Result<(), Error> {
        if self.overlapping(start, end).is_empty() { Ok(()) } else { Err(Error::AlreadyMapped) }
    }

    fn check_mapped(&self, start: u64, end: u64) -> Result<(), Error> {
        let mut at = start;
        for (s, r) in self.overlapping(start, end) {
            if s > at {
                return Err(Error::NotMapped);
            }
            at = r.end;
        }
        if at >= end { Ok(()) } else { Err(Error::NotMapped) }
    }

    /// Makes `addr` a region boundary.
    fn split(&mut self, addr: u64) {
        // Both parts are shown anew, without guards.
        if let Some((s, end)) = self.regions.range(..addr).next_back().map(|(&s, r)| (s, r.end)).filter(|&(_, end)| end > addr) {
            self.touch(s, end);
        }
        let Some((&start, region)) = self.regions.range_mut(..addr).next_back() else { return };
        if region.end > addr {
            let mut tail = region.clone();
            tail.offset += addr - start;
            region.end = addr;
            let head = region.clone();
            self.show(start, &head);
            self.show(addr, &tail);
            self.regions.insert(addr, tail);
        }
    }
}

fn check_range(addr: u64, size: u64) -> Result<u64, Error> {
    let end = addr.checked_add(size).ok_or(Error::BadRange)?;
    if size == 0 || (addr | size) & (PAGE_SIZE - 1) != 0 || end > ADDR_END {
        return Err(Error::BadRange);
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x71_0000_0000;

    #[test]
    fn access_across_pages_and_faults() {
        let m = Memory::new();
        m.map(BASE, 0x2000, Perm::RW, 0).unwrap();
        m.write(BASE + 0xffc, 0x1122_3344_5566_7788u64.to_le_bytes()).unwrap();
        assert_eq!(u64::from_le_bytes(m.read(BASE + 0xffc).unwrap()), 0x1122_3344_5566_7788);
        assert_eq!(m.read::<8>(BASE + 0x1ffc), Err(Fault { addr: BASE + 0x2000, write: false }));
        assert!(m.write(BASE + 0x1ffc, [9u8; 8]).is_err());
        assert_eq!(m.read::<4>(BASE + 0x1ffc), Ok([0; 4]), "a faulting write must change nothing");
        assert!(m.read::<1>(u64::MAX).is_err());
    }

    #[test]
    fn aliases_share_memory_and_outlive_the_source() {
        let m = Memory::new();
        m.map(BASE, 0x3000, Perm::RW, 0).unwrap();
        m.protect(BASE + 0x1000, 0x1000, Perm::R).unwrap();
        m.alias(0x10000, BASE + 0x800 - 0x800, 0x3000, Perm::RW, 1).unwrap();
        m.write(0x11004, [7u8]).unwrap();
        assert_eq!(m.read(BASE + 0x1004), Ok([7u8]));
        m.unmap(BASE, 0x3000).unwrap();
        assert_eq!(m.read(0x11004), Ok([7u8]));
        assert!(m.read::<1>(BASE).is_err());
    }

    #[test]
    fn protect_splits_and_tracks_code() {
        let m = Memory::new();
        m.map(BASE, 0x3000, Perm::RW, 5).unwrap();
        m.write(BASE + 0x1000, [1u8]).unwrap();
        m.protect(BASE + 0x1000, 0x1000, Perm::RX).unwrap();
        let q = m.query(BASE + 0x1234);
        assert_eq!((q.start, q.end, q.perm, q.state), (BASE + 0x1000, BASE + 0x2000, Perm::RX, 5));
        assert!(m.write(BASE + 0x1000, [2u8]).is_err());
        let version = m.code_version();
        m.write_forced(BASE + 0x1000, &[3]).unwrap();
        assert_ne!(m.code_version(), version);
        assert_eq!(m.read(BASE + 0x1000), Ok([3u8]));
        let gap = m.query(0);
        assert_eq!((gap.start, gap.end, gap.mapped), (0, BASE, false));
        assert_eq!(m.query(BASE + 0x3000).end, ADDR_END);
    }

    /// The window has to show what the page tables do.
    #[test]
    fn window_follows_the_mappings() {
        let m = Memory::new();
        let Some(base) = m.window() else { return };
        // SAFETY: only used for pages that are mapped at that time.
        let shown = |addr: u64| unsafe { base.add(addr as usize).read_volatile() };
        m.map(BASE, 0x5000, Perm::RW, 0).unwrap();
        for page in 0..5u8 {
            m.write(BASE + page as u64 * 0x1000, [page + 1]).unwrap();
        }
        m.protect(BASE + 0x1000, 0x2000, Perm::R).unwrap();
        m.unmap(BASE + 0x2000, 0x1000).unwrap();
        m.alias(0x1000, BASE + 0x3000, 0x2000, Perm::RW, 0).unwrap();
        for (addr, value) in [(0, 1), (0x1000, 2), (0x3000, 4), (0x4000, 5)] {
            assert_eq!(shown(BASE + addr), value);
        }
        m.write(0x1000, [9u8]).unwrap();
        assert_eq!((shown(BASE + 0x3000), shown(0x1000), shown(0x2000)), (9, 9, 5));
        // Free space has to join again to take something larger.
        m.unmap(BASE, 0x2000).unwrap();
        m.unmap(BASE + 0x3000, 0x2000).unwrap();
        m.map(BASE - 0x1000, 0x8000, Perm::RW, 0).unwrap();
        m.write(BASE + 0x2000, [7u8]).unwrap();
        assert_eq!((shown(BASE), shown(BASE + 0x2000), shown(0x1000)), (0, 7, 9));
    }

    #[test]
    fn watches_notice_writes() {
        for m in [Memory::new(), Memory::without_window()] {
            m.map(BASE, 0x5000, Perm::RW, 0).unwrap();
            let numbers = std::cell::RefCell::new(rustc_hash::FxHashMap::default());
            let start = |at: u64, size: u64| {
                let number = m.watch(at, size);
                numbers.borrow_mut().insert((at, size), number);
                number.is_some()
            };
            let same = |at: u64, size: u64| {
                let number = numbers.borrow().get(&(at, size)).copied().flatten();
                number.is_some_and(|n| m.unchanged(at, size, n))
            };
            let (a, b) = ((BASE + 0x100, 0x1800), (BASE + 0x1900, 0x700));
            assert!(!same(a.0, a.1));
            assert!(start(a.0, a.1) && start(b.0, b.1));
            m.write(BASE + 0x2000, [1u8]).unwrap();
            assert!(same(a.0, a.1) && same(b.0, b.1));
            m.write(BASE + 0x20, [2u8]).unwrap();
            assert!(!same(a.0, a.1) && same(b.0, b.1), "pages count as a whole");
            assert!(start(a.0, a.1));
            m.write_forced(BASE + 0x1000, &[3; 8]).unwrap();
            assert!(!same(a.0, a.1) && !same(b.0, b.1));
            assert_eq!((m.read(BASE + 0x20), m.read(BASE + 0x1007)), (Ok([2u8]), Ok([3u8])));
            // Changes to mappings end watches as well.
            assert!(start(b.0, b.1));
            m.alias(0x1_0000, BASE + 0x1000, 0x1000, Perm::RW, 0).unwrap();
            assert!(!same(b.0, b.1) && !start(b.0, b.1), "the other address can change it");
            m.unmap(0x1_0000, 0x1000).unwrap();
            assert!(start(b.0, b.1));
            m.protect(BASE + 0x4000, 0x1000, Perm::R).unwrap();
            assert!(!same(b.0, b.1));
            m.write(BASE + 0x1900, [4u8]).unwrap();
            assert!(!start(BASE + 0x4000, 0x2000), "not mapped");
            // Whoever looked before a write does not take the watch of somebody who looked after it for theirs.
            let early = m.watch(a.0, a.1).unwrap();
            m.write(a.0, [7u8]).unwrap();
            let late = m.watch(a.0, a.1).unwrap();
            assert!(!m.unchanged(a.0, a.1, early) && m.unchanged(a.0, a.1, late));
            assert_eq!(m.watch(a.0, a.1), Some(late));
            // Memory that was mapped in two pieces.
            m.map(BASE + 0x5000, 0x3000, Perm::RW, 0).unwrap();
            m.protect(BASE + 0x4000, 0x1000, Perm::RW).unwrap();
            let both = (BASE + 0x4800, 0x1000);
            for at in [0x4900, 0x5700] {
                assert!(start(both.0, both.1) && same(both.0, both.1));
                m.write(BASE + 0x6000, [5u8]).unwrap();
                assert!(same(both.0, both.1));
                m.write(BASE + at, [6u8]).unwrap();
                assert!(!same(both.0, both.1), "{at:#x}");
            }
        }
    }

    #[test]
    fn rejects_bad_ranges() {
        let m = Memory::new();
        m.map(BASE, 0x1000, Perm::RW, 0).unwrap();
        assert_eq!(m.map(BASE, 0x1000, Perm::RW, 0), Err(Error::AlreadyMapped));
        assert_eq!(m.map(BASE + 1, 0x1000, Perm::RW, 0), Err(Error::BadRange));
        assert_eq!(m.map(ADDR_END, 0x1000, Perm::RW, 0), Err(Error::BadRange));
        assert_eq!(m.unmap(BASE, 0x2000), Err(Error::NotMapped));
    }
}
