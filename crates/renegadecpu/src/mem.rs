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

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::host::{Backing, Window};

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
    backing: Arc<Backing>,
    offset: u64,
    size: u64,
}

impl Shared {
    pub fn new(size: u64) -> Shared {
        let size = size.max(1).next_multiple_of(PAGE_SIZE);
        Shared { backing: Arc::new(Backing::new(size)), offset: 0, size }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn read(&self, at: usize, out: &mut [u8]) {
        assert!(at + out.len() <= self.size as usize);
        // SAFETY: just checked, and guests expect that others write at the same time.
        unsafe { std::ptr::copy_nonoverlapping(self.backing.ptr.add(self.offset as usize + at), out.as_mut_ptr(), out.len()) }
    }

    pub fn write(&self, at: usize, data: &[u8]) {
        assert!(at + data.len() <= self.size as usize);
        // SAFETY: just checked, and guests expect that others write at the same time.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), self.backing.ptr.add(self.offset as usize + at), data.len()) }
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
}

impl Tables {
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
    /// Ranges that were not written since someone asked, by start and size.
    watches: HashSet<(u64, u64)>,
    /// Pages where the next write takes the slow path, because of the watches.
    guarded: BTreeSet<u64>,
    /// Memory that was taken away, and when.
    leaving: Vec<(Instant, Arc<Backing>)>,
}

impl Space {
    fn new() -> Space {
        /// Accesses that start inside the address space may end past it.
        const MARGIN: u64 = 0x1_0000;
        let tables = Tables { read: PageTable::new(), write: PageTable::new(), code_version: AtomicU64::new(0) };
        Space {
            tables: Arc::new(tables),
            regions: BTreeMap::new(),
            window: Window::new(ADDR_END + MARGIN),
            watches: HashSet::new(),
            guarded: BTreeSet::new(),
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
        self.insert(addr, Region { end, perm, state, backing: shared.backing.clone(), offset: shared.offset });
        Ok(())
    }

    /// The memory behind a range, if it is one mapping.
    fn share(&self, addr: u64, size: u64) -> Result<Shared, Error> {
        let end = check_range(addr, size)?;
        let (&start, r) = self.regions.range(..=addr).next_back().ok_or(Error::NotMapped)?;
        if r.end < end {
            return Err(Error::NotMapped);
        }
        Ok(Shared { backing: r.backing.clone(), offset: r.offset + (addr - start), size })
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

    /// Starts to notice writes to a range. `false` if that is not possible there.
    fn watch(&mut self, addr: u64, size: u64) -> bool {
        let Some(end) = addr.checked_add(size).filter(|&end| size != 0 && end <= ADDR_END) else { return false };
        let (from, to) = (addr & !(PAGE_SIZE - 1), end.next_multiple_of(PAGE_SIZE));
        let region = self.regions.range(..=from).next_back().filter(|(_, r)| to <= r.end);
        let Some((&start, region)) = region else { return false };
        // The same memory at another address could change without a sign here.
        let (offset, backing) = (region.offset + (from - start), Arc::as_ptr(&region.backing));
        let shared = self.regions.iter().any(|(&s, r)| {
            let overlaps = r.offset < offset + (to - from) && offset < r.offset + (r.end - s);
            s != start && Arc::as_ptr(&r.backing) == backing && overlaps
        });
        if shared || region.perm.has(Perm::X) {
            return false;
        }
        if region.perm.has(Perm::W) {
            // Whole runs of pages at once, since the host is slow at this.
            let mut at = from;
            while at < to {
                let guarded = |page: u64| self.guarded.contains(&(page >> PAGE_BITS));
                let mut next = at + PAGE_SIZE;
                if !guarded(at) {
                    while next < to && !guarded(next) {
                        next += PAGE_SIZE;
                    }
                    if self.window.as_mut().is_some_and(|w| !w.protect(at, next, false)) {
                        return false;
                    }
                    for page in at >> PAGE_BITS..next >> PAGE_BITS {
                        self.tables.write.set(page, std::ptr::null_mut());
                        self.guarded.insert(page);
                    }
                }
                at = next;
            }
        } else {
            self.guarded.extend(from >> PAGE_BITS..to >> PAGE_BITS);
        }
        self.watches.insert((addr, size));
        true
    }

    /// Whether nothing wrote to the range since `watch` was called for it.
    fn unchanged(&self, addr: u64, size: u64) -> bool {
        self.watches.contains(&(addr, size))
    }

    /// Ends all watches of the pages in a range.
    fn touch(&mut self, start: u64, end: u64) {
        if self.guarded.is_empty() {
            return;
        }
        let pages = start >> PAGE_BITS..end.div_ceil(PAGE_SIZE);
        let hit: Vec<u64> = self.guarded.range(pages).copied().collect();
        let (Some(&first), Some(&last)) = (hit.first(), hit.last()) else { return };
        let (from, to) = (first << PAGE_BITS, (last + 1) << PAGE_BITS);
        self.watches.retain(|&(at, size)| at >= to || at + size <= from);
        for run in hit.chunk_by(|a, b| a + 1 == *b) {
            for &page in run {
                self.guarded.remove(&page);
            }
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
            window.protect(from, to, true);
        }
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
            let (a, b) = ((BASE + 0x100, 0x1800), (BASE + 0x1900, 0x700));
            assert!(!m.unchanged(a.0, a.1));
            assert!(m.watch(a.0, a.1) && m.watch(b.0, b.1));
            m.write(BASE + 0x2000, [1u8]).unwrap();
            assert!(m.unchanged(a.0, a.1) && m.unchanged(b.0, b.1));
            m.write(BASE + 0x20, [2u8]).unwrap();
            assert!(!m.unchanged(a.0, a.1) && m.unchanged(b.0, b.1), "pages count as a whole");
            assert!(m.watch(a.0, a.1));
            m.write_forced(BASE + 0x1000, &[3; 8]).unwrap();
            assert!(!m.unchanged(a.0, a.1) && !m.unchanged(b.0, b.1));
            assert_eq!((m.read(BASE + 0x20), m.read(BASE + 0x1007)), (Ok([2u8]), Ok([3u8])));
            // Changes to mappings end watches as well.
            assert!(m.watch(b.0, b.1));
            m.alias(0x1_0000, BASE + 0x1000, 0x1000, Perm::RW, 0).unwrap();
            assert!(!m.unchanged(b.0, b.1) && !m.watch(b.0, b.1), "the other address can change it");
            m.unmap(0x1_0000, 0x1000).unwrap();
            assert!(m.watch(b.0, b.1));
            m.protect(BASE + 0x4000, 0x1000, Perm::R).unwrap();
            assert!(!m.unchanged(b.0, b.1));
            m.write(BASE + 0x1900, [4u8]).unwrap();
            assert!(!m.watch(BASE + 0x4000, 0x2000), "not mapped");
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
