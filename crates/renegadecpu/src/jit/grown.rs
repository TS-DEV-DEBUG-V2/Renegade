// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/grown.rs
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

//! A list that one thread adds to while others read it, without locks. Compiled code needs it in the middle of a fault.

use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

const CHUNK: usize = 1 << 10;
const CHUNKS: usize = 1 << 14;

/// Entries never move.
pub struct Grown<T: Copy> {
    chunks: Box<[AtomicPtr<T>]>,
    len: AtomicUsize,
}

// SAFETY: entries are plain data, and are complete before the length says that they are there.
unsafe impl<T: Copy + Send + Sync> Send for Grown<T> {}
unsafe impl<T: Copy + Send + Sync> Sync for Grown<T> {}

impl<T: Copy> Grown<T> {
    pub fn new() -> Grown<T> {
        Grown { chunks: (0..CHUNKS).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(), len: AtomicUsize::new(0) }
    }

    pub fn len(&self) -> usize {
        self.len.load(Ordering::Acquire)
    }

    pub fn get(&self, i: usize) -> Option<&T> {
        // SAFETY: entries before the length were written, and their chunks stay.
        (i < self.len()).then(|| unsafe { &*self.chunks[i / CHUNK].load(Ordering::Acquire).add(i % CHUNK) })
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        (0..self.len()).map_while(|i| self.get(i))
    }

    /// Adds an entry.
    ///
    /// # Safety
    /// Only one thread may do this at a time.
    pub unsafe fn push(&self, value: T) {
        let i = self.len.load(Ordering::Relaxed);
        let chunk = &self.chunks[i / CHUNK];
        let mut at = chunk.load(Ordering::Relaxed);
        if at.is_null() {
            at = Box::into_raw(vec![value; CHUNK].into_boxed_slice()).cast();
            chunk.store(at, Ordering::Release);
        }
        // SAFETY: inside of the chunk, and nobody reads it before the length changes.
        unsafe { at.add(i % CHUNK).write(value) };
        self.len.store(i + 1, Ordering::Release);
    }

    /// Forgets everything.
    ///
    /// # Safety
    /// Nobody may read or add meanwhile.
    pub unsafe fn clear(&self) {
        self.len.store(0, Ordering::Release);
    }
}

impl<T: Copy> Drop for Grown<T> {
    fn drop(&mut self) {
        for chunk in self.chunks.iter().map(|c| c.load(Ordering::Relaxed)).filter(|c| !c.is_null()) {
            // SAFETY: made in `push` with this length.
            drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(chunk, CHUNK)) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_only_see_whole_entries() {
        const COUNT: usize = 5000;
        let list = Grown::new();
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    while list.len() < COUNT {
                        let len = list.len();
                        if len > 0 {
                            assert_eq!(list.get(len - 1), Some(&(len - 1, !(len - 1))));
                        }
                        assert!(list.get(COUNT).is_none());
                    }
                });
            }
            // SAFETY: nobody else adds anything.
            (0..COUNT).for_each(|i| unsafe { list.push((i, !i)) });
        });
        assert!(list.iter().enumerate().all(|(i, v)| v.0 == i));
    }
}
