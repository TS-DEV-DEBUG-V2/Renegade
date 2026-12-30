// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/arena.rs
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

//! Executable memory for compiled code.

const SIZE: usize = 256 << 20;

#[cfg(windows)]
mod os {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn VirtualAlloc(addr: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(addr: *mut c_void, size: usize, kind: u32) -> i32;
    }

    const COMMIT_RESERVE: u32 = 0x3000;
    const EXECUTE_READWRITE: u32 = 0x40;
    const RELEASE: u32 = 0x8000;

    pub fn alloc(size: usize) -> *mut u8 {
        // SAFETY: asks for new memory at any address.
        unsafe { VirtualAlloc(std::ptr::null_mut(), size, COMMIT_RESERVE, EXECUTE_READWRITE).cast() }
    }

    /// # Safety
    /// `ptr` came from `alloc` and nothing uses it any more.
    pub unsafe fn free(ptr: *mut u8, _size: usize) {
        VirtualFree(ptr.cast(), 0, RELEASE);
    }
}

#[cfg(target_os = "linux")]
mod os {
    use std::ffi::c_void;

    extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
    }

    const READ_WRITE_EXEC: i32 = 7;
    const PRIVATE_ANONYMOUS: i32 = 0x22;

    pub fn alloc(size: usize) -> *mut u8 {
        // SAFETY: asks for new memory at any address.
        let ptr = unsafe { mmap(std::ptr::null_mut(), size, READ_WRITE_EXEC, PRIVATE_ANONYMOUS, -1, 0) };
        if ptr as isize == -1 { std::ptr::null_mut() } else { ptr.cast() }
    }

    /// # Safety
    /// `ptr` came from `alloc` and nothing uses it any more.
    pub unsafe fn free(ptr: *mut u8, size: usize) {
        munmap(ptr.cast(), size);
    }
}

pub struct Arena {
    base: *mut u8,
    used: usize,
}

// SAFETY: this is only the memory itself.
unsafe impl Send for Arena {}

impl Arena {
    pub fn new() -> std::io::Result<Arena> {
        let base = os::alloc(SIZE);
        if base.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Arena { base, used: 0 })
    }

    /// Where the next block will go.
    pub fn next(&self) -> u64 {
        self.base as u64 + self.used as u64
    }

    #[cfg(feature = "profile")]
    pub fn base(&self) -> u64 {
        self.base as u64
    }

    #[cfg(feature = "profile")]
    pub fn code(&self) -> &[u8] {
        // SAFETY: everything up to `used` was written.
        unsafe { std::slice::from_raw_parts(self.base, self.used) }
    }

    /// Copies in code assembled for `next()`. `false` means that the arena is full.
    #[must_use]
    pub fn push(&mut self, code: &[u8]) -> bool {
        if code.len() > SIZE - self.used {
            return false;
        }
        // SAFETY: the range was just checked.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), self.base.add(self.used), code.len()) };
        self.used = (self.used + code.len()).next_multiple_of(16).min(SIZE);
        true
    }

    /// Room for code that is read from elsewhere. `None` if there is not enough.
    pub fn extend(&mut self, length: usize) -> Option<&mut [u8]> {
        if length > SIZE - self.used {
            return None;
        }
        // SAFETY: the range was just checked, and the memory starts as zeros.
        let place = unsafe { std::slice::from_raw_parts_mut(self.base.add(self.used), length) };
        self.used = (self.used + length).next_multiple_of(16).min(SIZE);
        Some(place)
    }

    /// All code after the first `skip` bytes.
    pub fn after(&self, skip: usize) -> &[u8] {
        assert!(skip <= self.used);
        // SAFETY: everything up to `used` was written, or is still zero.
        unsafe { std::slice::from_raw_parts(self.base.add(skip), self.used - skip) }
    }

    /// Forgets all code after the first `keep` bytes.
    pub fn truncate(&mut self, keep: usize) {
        self.used = self.used.min(keep);
    }

    pub fn used(&self) -> usize {
        self.used
    }

    /// Points the `jmp rel32` at `site` to `target`. Other cores may be running it, and see the old or the new one, as the
    /// distance lies in 8 aligned bytes.
    pub fn patch_jump(&mut self, site: u64, target: u64) {
        let at = (site - self.base as u64) as usize;
        assert!(at + 5 <= self.used);
        let rel = target.wrapping_sub(site + 5) as i32;
        debug_assert!((site + 1) % 8 <= 4);
        // SAFETY: inside the arena, as just checked. Written in one piece, which Rust has no name for at such addresses.
        unsafe { std::arch::asm!("mov dword ptr [{at}], {rel:e}", at = in(reg) self.base.add(at + 1), rel = in(reg) rel) };
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        // SAFETY: allocated in `new`. Compiled code only runs while the JIT is borrowed.
        unsafe { os::free(self.base, SIZE) }
    }
}
