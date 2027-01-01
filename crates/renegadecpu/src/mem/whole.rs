// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/mem/whole.rs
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

//! Guest memory for several host threads at once.
//!
//! Reads and writes go through the page tables without waiting for anyone. Whatever changes what is mapped or watched
//! takes a lock, and so do writes that somebody watches. Memory that is taken away stays with the host for a while, as
//! another thread may just be about to use it.

use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{Error, Fault, Perm, RegionInfo, Shared, Space, Tables, PAGE_BITS, PAGE_SIZE};
use crate::host::Window;

pub struct Memory {
    pub(super) tables: Arc<Tables>,
    space: Mutex<Space>,
    /// Where the window starts, which never changes.
    window: Option<usize>,
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

impl Memory {
    pub fn new() -> Memory {
        Memory::with(Space::new())
    }

    /// Memory as on hosts that cannot show it at guest addresses, which is slower.
    pub fn without_window() -> Memory {
        Memory::with(Space::without_window())
    }

    fn with(space: Space) -> Memory {
        let window = space.window.as_ref().map(|w| Window::base(w) as usize);
        Memory { tables: space.tables.clone(), space: Mutex::new(space), window }
    }

    pub(super) fn space(&self) -> MutexGuard<'_, Space> {
        self.space.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Maps zeroed memory.
    pub fn map(&self, addr: u64, size: u64, perm: Perm, state: u32) -> Result<(), Error> {
        self.space().map(addr, size, perm, state)
    }

    /// Maps `dst` to the same host memory as `src`.
    pub fn alias(&self, dst: u64, src: u64, size: u64, perm: Perm, state: u32) -> Result<(), Error> {
        self.needs_all(src, size)?;
        self.space().alias(dst, src, size, perm, state)
    }

    pub fn map_shared(&self, addr: u64, shared: &Shared, perm: Perm, state: u32) -> Result<(), Error> {
        self.space().map_shared(addr, shared, perm, state)
    }

    /// The memory behind a range, if it is one mapping.
    pub fn share(&self, addr: u64, size: u64) -> Result<Shared, Error> {
        self.needs_all(addr, size)?;
        self.space().share(addr, size)
    }

    pub fn unmap(&self, addr: u64, size: u64) -> Result<(), Error> {
        self.needs_all(addr, size)?;
        self.space().unmap(addr, size)
    }

    pub fn protect(&self, addr: u64, size: u64, perm: Perm) -> Result<(), Error> {
        self.needs_all(addr, size)?;
        self.space().protect(addr, size, perm)
    }

    pub fn set_state(&self, addr: u64, size: u64, state: u32) -> Result<(), Error> {
        self.space().set_state(addr, size, state)
    }

    /// The region holding `addr`, or the unmapped gap around it.
    pub fn query(&self, addr: u64) -> RegionInfo {
        self.space().query(addr)
    }

    #[inline(always)]
    pub fn read<const N: usize>(&self, addr: u64) -> Result<[u8; N], Fault> {
        self.needs(addr, N);
        let offset = (addr & (PAGE_SIZE - 1)) as usize;
        let page = self.tables.read.get(addr);
        if !page.is_null() && offset + N <= PAGE_SIZE as usize {
            // SAFETY: the table points to a whole live page and the access stays inside it.
            return Ok(unsafe { page.add(offset).cast::<[u8; N]>().read() });
        }
        let mut out = [0; N];
        self.read_bytes(addr, &mut out)?;
        Ok(out)
    }

    #[inline(always)]
    pub fn write<const N: usize>(&self, addr: u64, value: [u8; N]) -> Result<(), Fault> {
        let offset = (addr & (PAGE_SIZE - 1)) as usize;
        let page = self.tables.write.get(addr);
        if !page.is_null() && offset + N <= PAGE_SIZE as usize {
            // SAFETY: as in `read`.
            unsafe { page.add(offset).cast::<[u8; N]>().write(value) };
            return Ok(());
        }
        self.write_bytes(addr, &value)
    }

    pub fn read_bytes(&self, addr: u64, out: &mut [u8]) -> Result<(), Fault> {
        self.needs(addr, out.len());
        self.tables.read_bytes(addr, out)
    }

    /// Writes as the guest would, honouring permissions. Nothing is written if any page faults.
    #[cold]
    pub fn write_bytes(&self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        if self.tables.asleep.has_any(addr, data.len()) {
            renegadelog::count!("written in sleeping pages", data.len());
            if let Some(done) = self.write_early(addr, data) {
                return done;
            }
        }
        self.needs(addr, data.len());
        renegadelog::count!("written the slow way", data.len());
        self.space().store(addr, data, true)
    }

    /// Writes on behalf of the loader or kernel, ignoring permissions.
    pub fn write_forced(&self, addr: u64, data: &[u8]) -> Result<(), Fault> {
        self.needs(addr, data.len());
        self.write_behind(addr, data)
    }

    /// Writes `new` if `old` is there, with nobody else in between. `bytes` is a power of two up to 16.
    pub fn compare_exchange(&self, addr: u64, bytes: u64, old: u128, new: u128) -> Result<bool, Fault> {
        const ORDER: Ordering = Ordering::SeqCst;
        self.needs(addr, bytes as usize);
        let page = self.tables.write.get(addr);
        let offset = addr & (PAGE_SIZE - 1);
        if addr % bytes != 0 {
            // No console allows this, so nothing depends on it.
            let mut now = [0; 16];
            self.read_bytes(addr, &mut now[..bytes as usize])?;
            let same = now[..bytes as usize] == old.to_le_bytes()[..bytes as usize];
            if same {
                self.write_bytes(addr, &new.to_le_bytes()[..bytes as usize])?;
            }
            return Ok(same);
        }
        let mut space = None;
        let at = if page.is_null() {
            // It stays locked, so that nobody starts to watch the page before the write.
            space.insert(self.space()).writable(addr, bytes)?
        } else {
            // SAFETY: inside of a live page.
            unsafe { page.add(offset as usize) }
        };
        // SAFETY: the address is aligned, and inside of a live page.
        let same = unsafe {
            match bytes {
                1 => AtomicU8::from_ptr(at).compare_exchange(old as u8, new as u8, ORDER, ORDER).is_ok(),
                2 => AtomicU16::from_ptr(at.cast()).compare_exchange(old as u16, new as u16, ORDER, ORDER).is_ok(),
                4 => AtomicU32::from_ptr(at.cast()).compare_exchange(old as u32, new as u32, ORDER, ORDER).is_ok(),
                8 => AtomicU64::from_ptr(at.cast()).compare_exchange(old as u64, new as u64, ORDER, ORDER).is_ok(),
                _ => wide(at.cast(), old, new),
            }
        };
        Ok(same)
    }

    /// Changes a word with nobody else in between, and returns what it was. `None` from `change` leaves it alone.
    pub fn update(&self, addr: u64, change: impl Fn(u32) -> Option<u32>) -> Result<u32, Fault> {
        loop {
            let old = u32::from_le_bytes(self.read(addr)?);
            match change(old) {
                Some(new) if !self.compare_exchange(addr, 4, old as u128, new as u128)? => {}
                _ => return Ok(old),
            }
        }
    }

    /// Everything that the guest can run, with its addresses in order.
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    pub(crate) fn each_code(&self, f: impl FnMut(u64, &[u8])) {
        self.space().each_code(f);
    }

    /// Starts to notice writes to a range, and gives the number of the watch. It stays the same until someone writes.
    /// `None` if that is not possible there.
    pub fn watch(&self, addr: u64, size: u64) -> Option<u64> {
        self.space().watch(addr, size)
    }

    /// Whether nothing wrote to the range since `watch` gave this number for it.
    pub fn unchanged(&self, addr: u64, size: u64, watch: u64) -> bool {
        self.tables.stamps.are_same(addr >> PAGE_BITS..(addr + size).div_ceil(PAGE_SIZE), watch)
    }

    /// First-level read and write tables, for code that walks them itself.
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    pub(crate) fn tables(&self) -> (*const u8, *const u8) {
        (self.tables.read.start(), self.tables.write.start())
    }

    /// Where the host shows guest address 0, if it shows guest memory.
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    pub(crate) fn window(&self) -> Option<*const u8> {
        self.window.map(|at| at as *const u8)
    }

    /// Goes up whenever code was written, unmapped or reprotected. Compiled code from before is then stale.
    #[inline(always)]
    pub fn code_version(&self) -> u64 {
        self.tables.code_version.load(Ordering::Acquire)
    }
}

/// # Safety
/// The address is valid and aligned to 16 bytes.
#[cfg(target_arch = "x86_64")]
unsafe fn wide(at: *mut u128, old: u128, new: u128) -> bool {
    // SAFETY: every processor since 2006 has it, and Windows 10 does not start without.
    unsafe { std::arch::x86_64::cmpxchg16b(at, old, new, Ordering::SeqCst, Ordering::SeqCst) == old }
}

#[cfg(not(target_arch = "x86_64"))]
unsafe fn wide(at: *mut u128, old: u128, new: u128) -> bool {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let same = at.read_volatile() == old;
    if same {
        at.write_volatile(new);
    }
    same
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x10_0000;

    #[test]
    fn exchanges_are_whole() {
        const THREADS: u32 = 4;
        const ROUNDS: u32 = 20_000;
        let mem = Memory::new();
        mem.map(BASE, 0x1000, Perm::RW, 0).unwrap();
        std::thread::scope(|scope| {
            for i in 0..THREADS {
                let mem = &mem;
                scope.spawn(move || {
                    for _ in 0..ROUNDS {
                        mem.update(BASE, |v| Some(v + 1)).unwrap();
                        // Two halves that always have to fit.
                        loop {
                            let old = u128::from_le_bytes(mem.read(BASE + 16).unwrap());
                            let half = (old as u64).wrapping_add(1);
                            let new = half as u128 | (half as u128) << 64;
                            if mem.compare_exchange(BASE + 16, 16, old, new).unwrap() {
                                assert_eq!(old as u64, (old >> 64) as u64);
                                break;
                            }
                        }
                        if i == 0 {
                            mem.watch(BASE, 0x100);
                        }
                    }
                });
            }
        });
        let total = (THREADS * ROUNDS) as u64;
        assert_eq!(u32::from_le_bytes(mem.read(BASE).unwrap()) as u64, total);
        assert_eq!(u64::from_le_bytes(mem.read(BASE + 24).unwrap()), total);
    }

    #[test]
    fn exchanges_respect_the_mapping() {
        let mem = Memory::new();
        mem.map(BASE, 0x1000, Perm::R, 0).unwrap();
        assert!(mem.compare_exchange(BASE, 4, 0, 1).is_err());
        assert!(mem.compare_exchange(BASE + 0x1000, 8, 0, 1).is_err());
        mem.protect(BASE, 0x1000, Perm::RW).unwrap();
        let watch = mem.watch(BASE, 0x1000).unwrap();
        assert_eq!(mem.compare_exchange(BASE, 2, 7, 1), Ok(false));
        assert_eq!(mem.compare_exchange(BASE, 2, 0, 1), Ok(true));
        assert!(!mem.unchanged(BASE, 0x1000, watch));
        assert_eq!(mem.read(BASE), Ok([1u8, 0, 0]));
    }
}
