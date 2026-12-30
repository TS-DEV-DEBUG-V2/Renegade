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
use std::rc::Rc;

use crate::host::{Backing, Window};

pub const ADDR_BITS: u32 = 39;
pub const PAGE_BITS: u32 = 12;
pub const PAGE_SIZE: u64 = 1 << PAGE_BITS;
/// Each second-level table covers 2 MiB.
pub const L2_BITS: u32 = 9;
const L2_LEN: usize = 1 << L2_BITS;
const L1_LEN: usize = 1 << (ADDR_BITS - PAGE_BITS - L2_BITS);
const ADDR_END: u64 = 1 << ADDR_BITS;

type L2 = [*mut u8; L2_LEN];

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
    backing: Rc<Backing>,
    offset: u64,
    size: u64,
}

impl Shared {
    pub fn new(size: u64) -> Shared {
        let size = size.max(1).next_multiple_of(PAGE_SIZE);
        Shared { backing: Rc::new(Backing::new(size)), offset: 0, size }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn read(&self, at: usize, out: &mut [u8]) {
        assert!(at + out.len() <= self.size as usize);
        // SAFETY: just checked, and the guest does not run at the same time.
        unsafe { std::ptr::copy_nonoverlapping(self.backing.ptr.add(self.offset as usize + at), out.as_mut_ptr(), out.len()) }
    }

    pub fn write(&self, at: usize, data: &[u8]) {
        assert!(at + data.len() <= self.size as usize);
        // SAFETY: just checked, and the guest does not run at the same time.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), self.backing.ptr.add(self.offset as usize + at), data.len()) }
    }
}

#[derive(Clone)]
struct Region {
    end: u64,
    perm: Perm,
    /// Horizon memory state, opaque here.
    state: u32,
    backing: Rc<Backing>,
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
    l1: Box<[*mut L2]>,
    /// Shared by every 2 MiB range with nothing mapped, so lookups never test the first level.
    empty: *mut L2,
}

impl PageTable {
    fn new() -> PageTable {
        let empty = Box::into_raw(Box::new([std::ptr::null_mut(); L2_LEN]));
        PageTable { l1: vec![empty; L1_LEN].into_boxed_slice(), empty }
    }

    fn set(&mut self, page: u64, ptr: *mut u8) {
        let slot = &mut self.l1[(page >> L2_BITS) as usize];
        if *slot == self.empty {
            if ptr.is_null() {
                return;
            }
            *slot = Box::into_raw(Box::new([std::ptr::null_mut(); L2_LEN]));
        }
        // SAFETY: a non-empty slot owns a live table, and the index is masked to its length.
        unsafe { (**slot)[page as usize & (L2_LEN - 1)] = ptr }
    }

    #[inline(always)]
    fn get(&self, addr: u64) -> *mut u8 {
        if addr >= ADDR_END {
            return std::ptr::null_mut();
        }
        let page = addr >> PAGE_BITS;
        // SAFETY: every slot points to a live table, and the index is masked to its length.
        unsafe { (*self.l1[(page >> L2_BITS) as usize])[page as usize & (L2_LEN - 1)] }
    }
}

impl Drop for PageTable {
    fn drop(&mut self) {
        for &table in self.l1.iter().filter(|&&t| t != self.empty) {
            // SAFETY: made by Box::into_raw in `set` and owned by one slot.
            drop(unsafe { Box::from_raw(table) });
        }
        // SAFETY: made by Box::into_raw in `new`.
        drop(unsafe { Box::from_raw(self.empty) });
    }
}

pub struct Memory {
    read: PageTable,
    write: PageTable,
    regions: BTreeMap<u64, Region>,
    window: Option<Window>,
    code_changed: bool,
    /// Ranges that were not written since someone asked, by start and size.
    watches: HashSet<(u64, u64)>,
    /// Pages where the next write takes the slow path, because of the watches.
    guarded: BTreeSet<u64>,
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

impl Memory {
    pub fn new() -> Memory {
        /// Accesses that start inside the address space may end past it.
        const MARGIN: u64 = 0x1_0000;
        Memory {
            read: PageTable::new(),
            write: PageTable::new(),
            regions: BTreeMap::new(),
            window: Window::new(ADDR_END + MARGIN),
            code_changed: false,
            watches: HashSet::new(),
            guarded: BTreeSet::new(),
        }
    }

    /// Memory as on hosts that cannot show it at guest addresses, which is slower.
    pub fn without_window() -> Memory {
        Memory { window: None, ..Memory::new() }
    }

    /// Maps zeroed memory.
    pub fn map(&mut self, addr: u64, size: u64, perm: Perm, state: u32) -> Result<(), Error> {
        let end = check_range(addr, size)?;
        self.check_free(addr, end)?;
        self.insert(addr, Region { end, perm, state, backing: Rc::new(Backing::new(size)), offset: 0 });
        Ok(())
    }

    /// Maps `dst` to the same host memory as `src`.
    pub fn alias(&mut self, dst: u64, src: u64, size: u64, perm: Perm, state: u32) -> Result<(), Error> {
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

    pub fn map_shared(&mut self, addr: u64, shared: &Shared, perm: Perm, state: u32) -> Result<(), Error> {
        let end = check_range(addr, shared.size)?;
        self.check_free(addr, end)?;
        self.insert(addr, Region { end, perm, state, backing: shared.backing.clone(), offset: shared.offset });
        Ok(())
    }

    /// The memory behind a range, if it is one mapping.
    pub fn share(&self, addr: u64, size: u64) -> Result<Shared, Error> {
        let end = check_range(addr, size)?;
        let (&start, r) = self.regions.range(..=addr).next_back().ok_or(Error::NotMapped)?;
        if r.end < end {
            return Err(Error::NotMapped);
        }
        Ok(Shared { backing: r.backing.clone(), offset: r.offset + (addr - start), size })
    }

    pub fn unmap(&mut self, addr: u64, size: u64) -> Result<(), Error> {
        let end = check_range(addr, size)?;
        self.check_mapped(addr, end)?;
        self.split(addr);
        self.split(end);
        self.touch(addr, end);
        for (start, region) in self.overlapping(addr, end) {
            self.code_changed |= region.perm.has(Perm::X);
            self.regions.remove(&start);
            if let Some(window) = &mut self.window {
                window.hide(start);
            }
            for page in start >> PAGE_BITS..region.end >> PAGE_BITS {
                self.read.set(page, std::ptr::null_mut());
                self.write.set(page, std::ptr::null_mut());
            }
        }
        Ok(())
    }

    pub fn protect(&mut self, addr: u64, size: u64, perm: Perm) -> Result<(), Error> {
        let end = check_range(addr, size)?;
        self.check_mapped(addr, end)?;
        self.split(addr);
        self.split(end);
        for (start, mut region) in self.overlapping(addr, end) {
            self.code_changed |= region.perm.has(Perm::X);
            region.perm = perm;
            self.insert(start, region);
        }
        Ok(())
    }

    pub fn set_state(&mut self, addr: u64, size: u64, state: u32) -> Result<(), Error> {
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
    pub fn query(&self, addr: u64) -> RegionInfo {
        let before = self.regions.range(..=addr).next_back();
        if let Some((&start, r)) = before.filter(|(_, r)| addr < r.end) {
            return RegionInfo { start, end: r.end, perm: r.perm, state: r.state, mapped: true };
        }
        let start = before.map_or(0, |(_, r)| r.end);
        let end = self.regions.range(addr..).next().map_or(ADDR_END.max(addr), |(&s, _)| s);
        RegionInfo { start, end, perm: Perm::NONE, state: 0, mapped: false }
    }

    #[inline(always)]
    pub fn read<const N: usize>(&self, addr: u64) -> Result<[u8; N], Fault> {
        let offset = (addr & (PAGE_SIZE - 1)) as usize;
        let page = self.read.get(addr);
        if !page.is_null() && offset + N <= PAGE_SIZE as usize {
            // SAFETY: the table points to a whole live page and the access stays inside it.
            return Ok(unsafe { page.add(offset).cast::<[u8; N]>().read() });
        }
        let mut out = [0; N];
        self.read_bytes(addr, &mut out)?;
        Ok(out)
    }

    #[inline(always)]
    pub fn write<const N: usize>(&mut self, addr: u64, value: [u8; N]) -> Result<(), Fault> {
        let offset = (addr & (PAGE_SIZE - 1)) as usize;
        let page = self.write.get(addr);
        if !page.is_null() && offset + N <= PAGE_SIZE as usize {
            // SAFETY: as in `read`.
            unsafe { page.add(offset).cast::<[u8; N]>().write(value) };
            return Ok(());
        }
        self.write_slow(addr, &value)
    }

    pub fn read_bytes(&self, addr: u64, out: &mut [u8]) -> Result<(), Fault> {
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

    #[cold]
    fn write_slow(&mut self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        self.store(addr, data, true)
    }

    /// Everything that the guest can run, with its addresses in order.
    pub(crate) fn each_code(&self, mut f: impl FnMut(u64, &[u8])) {
        let mut data = Vec::new();
        for (&start, region) in self.regions.iter().filter(|(_, r)| r.perm.has(Perm::X)) {
            data.resize((region.end - start) as usize, 0);
            if self.read_bytes(start, &mut data).is_ok() {
                f(start, &data);
            }
        }
    }

    /// Writes as the guest would, honouring permissions. Nothing is written if any page faults.
    pub fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        self.store(addr, data, true)
    }

    /// Writes on behalf of the loader or kernel, ignoring permissions.
    pub fn write_forced(&mut self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        self.store(addr, data, false)
    }

    fn store(&mut self, addr: u64, data: &[u8], check: bool) -> Result<(), Fault> {
        let mut chunks = Vec::new();
        let mut done = 0;
        while done < data.len() {
            let at = addr.wrapping_add(done as u64);
            let region = self.regions.range(..=at).next_back().filter(|(_, r)| at < r.end);
            let Some((&start, r)) = region.filter(|(_, r)| !check || r.perm.has(Perm::W)) else {
                return Err(Fault { addr: at, write: true });
            };
            let len = ((r.end - at) as usize).min(data.len() - done);
            self.code_changed |= r.perm.has(Perm::X);
            // SAFETY: the backing covers the whole region and `at` is inside it.
            chunks.push((unsafe { r.backing.ptr.add((r.offset + at - start) as usize) }, done, len));
            done += len;
        }
        self.touch(addr, addr + data.len() as u64);
        for (ptr, from, len) in chunks {
            // SAFETY: `len` was limited to the region and to `data`.
            unsafe { std::ptr::copy_nonoverlapping(data[from..].as_ptr(), ptr, len) };
        }
        Ok(())
    }

    /// Starts to notice writes to a range. `false` if that is not possible there.
    pub fn watch(&mut self, addr: u64, size: u64) -> bool {
        let Some(end) = addr.checked_add(size).filter(|&end| size != 0 && end <= ADDR_END) else { return false };
        let (from, to) = (addr & !(PAGE_SIZE - 1), end.next_multiple_of(PAGE_SIZE));
        let region = self.regions.range(..=from).next_back().filter(|(_, r)| to <= r.end);
        let Some((&start, region)) = region else { return false };
        // The same memory at another address could change without a sign here.
        let (offset, backing) = (region.offset + (from - start), Rc::as_ptr(&region.backing));
        let shared = self.regions.iter().any(|(&s, r)| {
            let overlaps = r.offset < offset + (to - from) && offset < r.offset + (r.end - s);
            s != start && Rc::as_ptr(&r.backing) == backing && overlaps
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
                        self.write.set(page, std::ptr::null_mut());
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
    pub fn unchanged(&self, addr: u64, size: u64) -> bool {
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
            self.write.set(page, unsafe { region.backing.ptr.add(offset as usize) });
        }
        if let Some(window) = &mut self.window {
            // If this fails, writes just keep taking the slow path.
            window.protect(from, to, true);
        }
    }

    /// First-level read and write tables, for code that walks them itself.
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    pub(crate) fn tables(&self) -> (*const u8, *const u8) {
        (self.read.l1.as_ptr().cast(), self.write.l1.as_ptr().cast())
    }

    /// Where the host shows guest address 0, if it shows guest memory.
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    pub(crate) fn window(&self) -> Option<*const u8> {
        self.window.as_ref().map(Window::base)
    }

    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    pub(crate) fn code_changed(&self) -> bool {
        self.code_changed
    }

    /// Whether code was written, unmapped or reprotected since the last call. Compiled code is then stale.
    pub fn take_code_changed(&mut self) -> bool {
        std::mem::take(&mut self.code_changed)
    }

    fn insert(&mut self, start: u64, region: Region) {
        self.touch(start, region.end);
        for page in start >> PAGE_BITS..region.end >> PAGE_BITS {
            let offset = region.offset + (page << PAGE_BITS) - start;
            // SAFETY: the backing covers the whole region.
            let ptr = unsafe { region.backing.ptr.add(offset as usize) };
            let readable = region.perm.has(Perm::R);
            let writable = region.perm.has(Perm::W) && !region.perm.has(Perm::X);
            self.read.set(page, if readable { ptr } else { std::ptr::null_mut() });
            self.write.set(page, if writable { ptr } else { std::ptr::null_mut() });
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
        let mut m = Memory::new();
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
        let mut m = Memory::new();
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
        let mut m = Memory::new();
        m.map(BASE, 0x3000, Perm::RW, 5).unwrap();
        m.write(BASE + 0x1000, [1u8]).unwrap();
        m.protect(BASE + 0x1000, 0x1000, Perm::RX).unwrap();
        let q = m.query(BASE + 0x1234);
        assert_eq!((q.start, q.end, q.perm, q.state), (BASE + 0x1000, BASE + 0x2000, Perm::RX, 5));
        assert!(m.write(BASE + 0x1000, [2u8]).is_err());
        assert!(!m.take_code_changed());
        m.write_forced(BASE + 0x1000, &[3]).unwrap();
        assert!(m.take_code_changed());
        assert_eq!(m.read(BASE + 0x1000), Ok([3u8]));
        let gap = m.query(0);
        assert_eq!((gap.start, gap.end, gap.mapped), (0, BASE, false));
        assert_eq!(m.query(BASE + 0x3000).end, ADDR_END);
    }

    /// The window has to show what the page tables do.
    #[test]
    fn window_follows_the_mappings() {
        let mut m = Memory::new();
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
        for mut m in [Memory::new(), Memory::without_window()] {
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
        let mut m = Memory::new();
        m.map(BASE, 0x1000, Perm::RW, 0).unwrap();
        assert_eq!(m.map(BASE, 0x1000, Perm::RW, 0), Err(Error::AlreadyMapped));
        assert_eq!(m.map(BASE + 1, 0x1000, Perm::RW, 0), Err(Error::BadRange));
        assert_eq!(m.map(ADDR_END, 0x1000, Perm::RW, 0), Err(Error::BadRange));
        assert_eq!(m.unmap(BASE, 0x2000), Err(Error::NotMapped));
    }
}
