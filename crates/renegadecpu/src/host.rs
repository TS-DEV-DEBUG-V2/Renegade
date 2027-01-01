// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/host.rs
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

//! Host memory that can appear at several addresses, and the window that shows guest memory at its guest addresses.
//!
//! With the window, compiled code reaches guest memory with one host instruction. Pages the guest may not use are not
//! there, so that the host faults, and `jit::fault` takes it from there.

use std::collections::BTreeMap;

/// What compiled code may do with pages.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Nothing,
    Read,
    Write,
}

/// Compiled code may reach this many bytes past both ends of the window, where there is never anything.
pub const GUARD: i32 = 1 << 16;

#[cfg(windows)]
mod os {
    use std::ffi::{c_char, c_void};
    use std::sync::OnceLock;

    type Handle = *mut c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileMappingW(file: Handle, security: *const c_void, protect: u32, high: u32, low: u32, name: *const u16) -> Handle;
        fn MapViewOfFile(section: Handle, access: u32, high: u32, low: u32, size: usize) -> *mut c_void;
        fn UnmapViewOfFile(at: *const c_void) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetCurrentProcess() -> Handle;
        fn GetModuleHandleA(name: *const c_char) -> Handle;
        fn GetProcAddress(module: Handle, name: *const c_char) -> *mut c_void;
        fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
        fn VirtualProtect(at: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    }

    type Allocate = unsafe extern "system" fn(Handle, *mut c_void, usize, u32, u32, *mut c_void, u32) -> *mut c_void;
    type MapView = unsafe extern "system" fn(Handle, Handle, *mut c_void, u64, usize, u32, u32, *mut c_void, u32) -> *mut c_void;
    type UnmapView = unsafe extern "system" fn(Handle, *mut c_void, u32) -> i32;

    /// Functions that only Windows 10 from 2018 on has.
    struct Placeholders {
        allocate: Allocate,
        map: MapView,
        unmap: UnmapView,
    }

    const NO_ACCESS: u32 = 1;
    const READ_ONLY: u32 = 2;
    const READ_WRITE: u32 = 4;
    const ALL_ACCESS: u32 = 0xf001f;
    const COALESCE: u32 = 1;
    const PRESERVE: u32 = 2;
    const REPLACE: u32 = 0x4000;
    const RESERVE: u32 = 0x2000;
    const PLACEHOLDER: u32 = 0x4_0000;
    const RELEASE: u32 = 0x8000;

    fn placeholders() -> Option<&'static Placeholders> {
        static FUNCTIONS: OnceLock<Option<Placeholders>> = OnceLock::new();
        // SAFETY: the types are those of the documented functions, and the module is never unloaded.
        let find = || unsafe {
            let module = GetModuleHandleA(c"kernelbase.dll".as_ptr());
            let get = |name: &std::ffi::CStr| {
                let f = GetProcAddress(module, name.as_ptr());
                (!f.is_null()).then_some(f)
            };
            Some(Placeholders {
                allocate: std::mem::transmute::<*mut c_void, Allocate>(get(c"VirtualAlloc2")?),
                map: std::mem::transmute::<*mut c_void, MapView>(get(c"MapViewOfFile3")?),
                unmap: std::mem::transmute::<*mut c_void, UnmapView>(get(c"UnmapViewOfFile2")?),
            })
        };
        FUNCTIONS.get_or_init(find).as_ref()
    }

    pub struct Section(Handle);

    impl Section {
        /// New zeroed memory, and where it is.
        pub fn new(size: usize) -> Option<(Section, *mut u8)> {
            let no_file = usize::MAX as Handle;
            // SAFETY: only asks for new memory.
            unsafe {
                let handle = CreateFileMappingW(
                    no_file, std::ptr::null(), READ_WRITE, (size as u64 >> 32) as u32, size as u32, std::ptr::null(),
                );
                if handle.is_null() {
                    return None;
                }
                let section = Section(handle);
                let at = MapViewOfFile(handle, ALL_ACCESS, 0, 0, size);
                (!at.is_null()).then_some((section, at.cast()))
            }
        }

        /// # Safety
        /// `at` came from `new`, and nothing uses it any more.
        pub unsafe fn unmap(at: *mut u8, _size: usize) {
            UnmapViewOfFile(at.cast());
        }
    }

    impl Drop for Section {
        fn drop(&mut self) {
            // SAFETY: the handle is ours. Views keep the memory alive on their own.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Reserves addresses, with more before and after that stay empty.
    pub fn reserve(size: usize, guard: usize) -> Option<*mut u8> {
        let f = placeholders()?;
        // SAFETY: only reserves new addresses.
        let at = unsafe {
            let process = GetCurrentProcess();
            (f.allocate)(process, std::ptr::null_mut(), size + 2 * guard, RESERVE | PLACEHOLDER, NO_ACCESS, std::ptr::null_mut(), 0)
        };
        if at.is_null() {
            return None;
        }
        // SAFETY: cuts the new range into the guards and the middle, which has to be a range of its own.
        unsafe {
            let middle = at.cast::<u8>().add(guard);
            VirtualFree(at, guard, RELEASE | PRESERVE);
            VirtualFree(middle.cast(), size, RELEASE | PRESERVE);
            Some(middle)
        }
    }

    /// # Safety
    /// The whole range came from `reserve` and has no views.
    pub unsafe fn release(at: *mut u8, size: usize, guard: usize) {
        for part in [at.sub(guard), at, at.add(size)] {
            VirtualFree(part.cast(), 0, RELEASE);
        }
    }

    /// Shows part of a section in a reserved range. `alone` if the range is all of a free one.
    ///
    /// # Safety
    /// The range is inside a free one, and the offset inside the section.
    pub unsafe fn map(at: *mut u8, size: usize, section: &Section, offset: u64, writable: bool, alone: bool) -> bool {
        let Some(f) = placeholders() else { return false };
        if !alone && VirtualFree(at.cast(), size, RELEASE | PRESERVE) == 0 {
            return false;
        }
        let protect = if writable { READ_WRITE } else { READ_ONLY };
        !(f.map)(section.0, GetCurrentProcess(), at.cast(), offset, size, REPLACE, protect, std::ptr::null_mut(), 0).is_null()
    }

    /// # Safety
    /// The range is one view made by `map`, and nothing uses it any more.
    pub unsafe fn unmap(at: *mut u8, _size: usize) {
        if let Some(f) = placeholders() {
            (f.unmap)(GetCurrentProcess(), at.cast(), PRESERVE);
        }
    }

    /// Changes what is allowed in pages that a view shows.
    ///
    /// # Safety
    /// The range is inside one view that was writable at first.
    pub unsafe fn protect(at: *mut u8, size: usize, access: super::Access) -> bool {
        let mut old = 0;
        renegadelog::count!("protections", size / 0x1000);
        let kind = match access {
            super::Access::Nothing => NO_ACCESS,
            super::Access::Read => READ_ONLY,
            super::Access::Write => READ_WRITE,
        };
        VirtualProtect(at.cast(), size, kind, &mut old) != 0
    }

    /// Makes one free range out of several that follow each other.
    ///
    /// # Safety
    /// All of the range is free.
    pub unsafe fn join(at: *mut u8, size: usize) {
        VirtualFree(at.cast(), size, RELEASE | COALESCE);
    }
}

#[cfg(target_os = "linux")]
mod os {
    use std::ffi::{c_char, c_void};

    extern "C" {
        fn mmap(at: *mut c_void, size: usize, protect: i32, flags: i32, file: i32, offset: i64) -> *mut c_void;
        fn munmap(at: *mut c_void, size: usize) -> i32;
        fn mprotect(at: *mut c_void, size: usize, protect: i32) -> i32;
        fn memfd_create(name: *const c_char, flags: u32) -> i32;
        fn ftruncate(file: i32, size: i64) -> i32;
        fn close(file: i32) -> i32;
    }

    const READ: i32 = 1;
    const READ_WRITE: i32 = 3;
    const SHARED: i32 = 1;
    const FIXED: i32 = 0x10;
    /// Private, anonymous, and without setting swap aside.
    const RESERVED: i32 = 0x4022;

    unsafe fn try_map(at: *mut u8, size: usize, protect: i32, flags: i32, file: i32, offset: u64) -> Option<*mut u8> {
        let at = mmap(at.cast(), size, protect, flags, file, offset as i64);
        (at as isize != -1).then_some(at.cast())
    }

    pub struct Section(i32);

    impl Section {
        /// New zeroed memory, and where it is.
        pub fn new(size: usize) -> Option<(Section, *mut u8)> {
            const CLOSE_ON_EXEC: u32 = 1;
            // SAFETY: only asks for new memory.
            unsafe {
                let file = memfd_create(c"guest".as_ptr(), CLOSE_ON_EXEC);
                if file < 0 {
                    return None;
                }
                let section = Section(file);
                if ftruncate(file, size as i64) != 0 {
                    return None;
                }
                let at = try_map(std::ptr::null_mut(), size, READ_WRITE, SHARED, file, 0)?;
                Some((section, at))
            }
        }

        /// # Safety
        /// `at` came from `new`, and nothing uses it any more.
        pub unsafe fn unmap(at: *mut u8, size: usize) {
            munmap(at.cast(), size);
        }
    }

    impl Drop for Section {
        fn drop(&mut self) {
            // SAFETY: the file is ours. Mappings keep the memory alive on their own.
            unsafe { close(self.0) };
        }
    }

    /// Reserves addresses, with more before and after that stay empty.
    pub fn reserve(size: usize, guard: usize) -> Option<*mut u8> {
        // SAFETY: only reserves new addresses.
        unsafe { try_map(std::ptr::null_mut(), size + 2 * guard, 0, RESERVED, -1, 0).map(|at| at.add(guard)) }
    }

    /// # Safety
    /// The whole range came from `reserve`, and nothing uses it any more.
    pub unsafe fn release(at: *mut u8, size: usize, guard: usize) {
        munmap(at.sub(guard).cast(), size + 2 * guard);
    }

    /// Shows part of a section in a reserved range.
    ///
    /// # Safety
    /// The range is inside a free one, and the offset inside the section.
    pub unsafe fn map(at: *mut u8, size: usize, section: &Section, offset: u64, writable: bool, _alone: bool) -> bool {
        try_map(at, size, if writable { READ_WRITE } else { READ }, SHARED | FIXED, section.0, offset).is_some()
    }

    /// # Safety
    /// The range is one view made by `map`, and nothing uses it any more.
    pub unsafe fn unmap(at: *mut u8, size: usize) {
        try_map(at, size, 0, RESERVED | FIXED, -1, 0);
    }

    /// # Safety
    /// The range is inside one view that was writable at first.
    pub unsafe fn protect(at: *mut u8, size: usize, access: super::Access) -> bool {
        let kind = match access {
            super::Access::Nothing => 0,
            super::Access::Read => READ,
            super::Access::Write => READ_WRITE,
        };
        mprotect(at.cast(), size, kind) == 0
    }

    /// # Safety
    /// Always fine, as free ranges have no borders here.
    pub unsafe fn join(_at: *mut u8, _size: usize) {}
}

/// Elsewhere there is no window, and memory is ordinary.
#[cfg(not(any(windows, target_os = "linux")))]
mod os {
    use std::alloc::{alloc_zeroed, dealloc, Layout};

    pub struct Section;

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 0x1000).expect("mapping too large for host")
    }

    impl Section {
        pub fn new(size: usize) -> Option<(Section, *mut u8)> {
            // SAFETY: callers never ask for nothing.
            let at = unsafe { alloc_zeroed(layout(size)) };
            (!at.is_null()).then_some((Section, at))
        }

        /// # Safety
        /// `at` came from `new`, and nothing uses it any more.
        pub unsafe fn unmap(at: *mut u8, size: usize) {
            dealloc(at, layout(size));
        }
    }

    pub fn reserve(_size: usize, _guard: usize) -> Option<*mut u8> {
        None
    }

    pub unsafe fn release(_at: *mut u8, _size: usize, _guard: usize) {}

    pub unsafe fn map(_at: *mut u8, _size: usize, _section: &Section, _offset: u64, _writable: bool, _alone: bool) -> bool {
        false
    }

    pub unsafe fn unmap(_at: *mut u8, _size: usize) {}

    pub unsafe fn protect(_at: *mut u8, _size: usize, _access: super::Access) -> bool {
        false
    }

    pub unsafe fn join(_at: *mut u8, _size: usize) {}
}

/// Zeroed host memory.
pub struct Backing {
    pub ptr: *mut u8,
    size: usize,
    section: os::Section,
}

// SAFETY: this is only the memory itself, and the handle can be used from any thread.
unsafe impl Send for Backing {}
unsafe impl Sync for Backing {}

impl Backing {
    pub fn new(size: u64) -> Backing {
        let size = usize::try_from(size).expect("mapping too large for host");
        let (section, ptr) = os::Section::new(size).expect("the host is out of memory");
        Backing { ptr, size, section }
    }
}

impl Drop for Backing {
    fn drop(&mut self) {
        // SAFETY: made in `new` with this size.
        unsafe { os::Section::unmap(self.ptr, self.size) }
    }
}

/// Reserved host addresses, one for each guest address.
pub struct Window {
    base: *mut u8,
    size: u64,
    /// Start and end of what is shown, and of what is not.
    views: BTreeMap<u64, u64>,
    free: BTreeMap<u64, u64>,
}

// SAFETY: nothing here belongs to a thread.
unsafe impl Send for Window {}

impl Window {
    /// `None` if the host cannot do this.
    pub fn new(size: u64) -> Option<Window> {
        let base = os::reserve(usize::try_from(size).ok()?, GUARD as usize)?;
        Some(Window { base, size, views: BTreeMap::new(), free: BTreeMap::from([(0, size)]) })
    }

    pub fn base(&self) -> *const u8 {
        self.base
    }

    /// Shows memory at a guest address with nothing there. If this fails, the pages just stay missing.
    pub fn show(&mut self, start: u64, end: u64, backing: &Backing, offset: u64, writable: bool) {
        let Some((&from, &to)) = self.free.range(..=start).next_back().filter(|(_, &to)| end <= to) else { return };
        assert!(start < end && offset + (end - start) <= backing.size as u64);
        let alone = (from, to) == (start, end);
        // SAFETY: the range is free, and both it and the offset were just checked.
        unsafe {
            let at = self.base.add(start as usize);
            let size = (end - start) as usize;
            if !os::map(at, size, &backing.section, offset, writable, alone) {
                // The range may have been cut out already.
                os::join(self.base.add(from as usize), (to - from) as usize);
                return;
            }
        }
        self.free.remove(&from);
        if from < start {
            self.free.insert(from, start);
        }
        if end < to {
            self.free.insert(end, to);
        }
        self.views.insert(start, end);
    }

    /// Changes what is allowed in pages of a view that `show` made writable. `false` if they are not in one view or the
    /// host does not let them change.
    pub fn protect(&mut self, start: u64, end: u64, access: Access) -> bool {
        let inside = self.views.range(..=start).next_back().is_some_and(|(_, &to)| end <= to);
        // SAFETY: just checked, and compiled code finds out by a fault, which it handles.
        inside && start < end && unsafe { os::protect(self.base.add(start as usize), (end - start) as usize, access) }
    }

    /// Hides everything that `show` put at `start`.
    pub fn hide(&mut self, start: u64) {
        let Some(end) = self.views.remove(&start) else { return };
        // SAFETY: this is a whole view, and compiled code finds out by a fault, which it handles.
        unsafe { os::unmap(self.base.add(start as usize), (end - start) as usize) };
        let (mut from, mut to) = (start, end);
        if let Some((&s, _)) = self.free.range(..start).next_back().filter(|(_, &e)| e == start) {
            self.free.remove(&s);
            from = s;
        }
        if let Some(e) = self.free.remove(&end) {
            to = e;
        }
        if (from, to) != (start, end) {
            // SAFETY: the parts are all free.
            unsafe { os::join(self.base.add(from as usize), (to - from) as usize) };
        }
        self.free.insert(from, to);
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        while let Some((&start, _)) = self.views.first_key_value() {
            self.hide(start);
        }
        // SAFETY: nothing is shown any more, so this is one free range.
        unsafe { os::release(self.base, self.size as usize, GUARD as usize) }
    }
}
