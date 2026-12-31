// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/heap.rs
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

//! Memory for everything that Renegade itself keeps. For each draw a dozen small pieces are made on one thread and dropped
//! on another, which the heap of Windows is slow at. Here each thread has a small stock of its own, and full or empty ones
//! are swapped as a whole, so that hardly anything ever waits.
//!
//! Only Windows on x86-64 has this. The heaps of other systems do about the same already.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub struct Heap;

/// Sizes up to this are kept in stock.
const LARGEST: usize = 256 << 10;
/// Steps of 16 bytes up to 128, and then four for each doubling.
const KINDS: usize = 8 + 4 * 11;
/// Pieces come from the system in blocks of this size, or one by one if they are not much smaller.
const BLOCK: usize = 256 << 10;
const ALIGNMENT: usize = 16;

/// What kind of piece holds so many bytes.
#[inline(always)]
const fn kind_of(size: usize) -> usize {
    if size <= 128 {
        return (size.saturating_sub(1)) / 16;
    }
    let size = size - 1;
    let log = size.ilog2() as usize;
    8 + (log - 7) * 4 + (size >> (log - 2) & 3)
}

const SIZES: [u32; KINDS] = {
    let mut all = [0; KINDS];
    let mut kind = 0;
    while kind < KINDS {
        all[kind] = if kind < 8 { (kind as u32 + 1) * 16 } else { (5 + (kind as u32 - 8) % 4) << (5 + (kind as u32 - 8) / 4) };
        kind += 1;
    }
    all
};

/// How many pieces a pile has at most.
const PILES: [u32; KINDS] = {
    let mut all = [0; KINDS];
    let mut kind = 0;
    while kind < KINDS {
        let fits = (64 << 10) / SIZES[kind];
        all[kind] = if fits > 64 { 64 } else if fits < 2 { 2 } else { fits };
        kind += 1;
    }
    all
};

/// A piece that nobody uses.
#[repr(C)]
struct Piece {
    next: *mut Piece,
    /// The next pile, if this is the first piece of one that is in the shared stock.
    pile: *mut Piece,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Pile {
    first: *mut Piece,
    count: u32,
}

const EMPTY: Pile = Pile { first: null_mut(), count: 0 };

/// What one thread has of a kind: the pile it uses, and one that is full or empty, so that it does not go back and forth.
#[derive(Clone, Copy)]
#[repr(C)]
struct Own {
    pile: Pile,
    other: *mut Piece,
}

#[repr(transparent)]
struct Stock([Own; KINDS]);

/// What all threads share of a kind. Piles here are always full.
struct Common {
    is_locked: AtomicBool,
    piles: UnsafeCell<*mut Piece>,
    /// The part of the last block that is still whole.
    rest: UnsafeCell<(usize, usize)>,
}

// SAFETY: it is only looked at with the lock.
unsafe impl Sync for Common {}

static COMMON: [Common; KINDS] = [const {
    Common { is_locked: AtomicBool::new(false), piles: UnsafeCell::new(null_mut()), rest: UnsafeCell::new((0, 0)) }
}; KINDS];

impl Common {
    fn with<T>(&self, work: impl FnOnce(&mut *mut Piece, &mut (usize, usize)) -> T) -> T {
        let mut tries = 0u32;
        while self.is_locked.swap(true, Ordering::Acquire) {
            tries += 1;
            // When the program ends, Windows stops all other threads wherever they are, and nobody opens the lock any more.
            // SAFETY: it only answers.
            if tries % 64 == 0 && unsafe { RtlDllShutdownInProgress() } != 0 {
                break;
            }
            if tries % 64 == 0 { std::thread::yield_now() } else { std::hint::spin_loop() }
        }
        // SAFETY: nobody else is here.
        let done = unsafe { work(&mut *self.piles.get(), &mut *self.rest.get()) };
        self.is_locked.store(false, Ordering::Release);
        done
    }
}

/// A pile of new pieces, or with memory running out as many as there are.
fn new_pile(kind: usize, rest: &mut (usize, usize)) -> Pile {
    let size = SIZES[kind] as usize;
    let mut pile = EMPTY;
    while pile.count < PILES[kind] {
        if rest.1 - rest.0 < size {
            let block = if size * 4 > BLOCK { size } else { BLOCK };
            // SAFETY: the size is not zero.
            let start = unsafe { System.alloc(Layout::from_size_align_unchecked(block, ALIGNMENT)) } as usize;
            if start == 0 {
                return pile;
            }
            *rest = (start, start + block);
        }
        let piece = rest.0 as *mut Piece;
        rest.0 += size;
        // SAFETY: inside of a block that nobody else uses.
        unsafe { piece.write(Piece { next: pile.first, pile: null_mut() }) };
        pile = Pile { first: piece, count: pile.count + 1 };
    }
    pile
}

#[cold]
#[inline(never)]
fn refill(own: &mut Own, kind: usize) -> *mut u8 {
    if !own.other.is_null() {
        own.pile = Pile { first: std::mem::replace(&mut own.other, null_mut()), count: PILES[kind] };
    } else {
        own.pile = COMMON[kind].with(|piles, rest| match *piles {
            first if first.is_null() => new_pile(kind, rest),
            first => {
                // SAFETY: piles in stock are alive, and full.
                *piles = unsafe { (*first).pile };
                Pile { first, count: PILES[kind] }
            }
        });
    }
    let piece = own.pile.first;
    if piece.is_null() {
        return null_mut();
    }
    // SAFETY: a free piece.
    own.pile = Pile { first: unsafe { (*piece).next }, count: own.pile.count - 1 };
    piece.cast()
}

fn give_back(kind: usize, first: *mut Piece) {
    COMMON[kind].with(|piles, _| {
        // SAFETY: the pile belongs to nobody else.
        unsafe { (*first).pile = *piles };
        *piles = first;
    });
}

/// The pile of a thread is full.
#[cold]
#[inline(never)]
fn put_away(own: &mut Own, kind: usize) {
    let full = std::mem::replace(&mut own.pile, EMPTY).first;
    let before = std::mem::replace(&mut own.other, full);
    if !before.is_null() {
        give_back(kind, before);
    }
}

type Done = unsafe extern "system" fn(*mut Stock);

#[link(name = "ntdll")]
extern "system" {
    fn RtlDllShutdownInProgress() -> u8;
}

#[link(name = "kernel32")]
extern "system" {
    fn TlsAlloc() -> u32;
    fn FlsAlloc(done: Option<Done>) -> u32;
    fn FlsSetValue(slot: u32, value: *mut Stock) -> i32;
    fn TlsSetValue(slot: u32, value: *mut Stock) -> i32;
}

/// Windows keeps this many values of a thread right in its description, where they are quick to get at.
const QUICK_SLOTS: u32 = 64;
const UNKNOWN: u32 = u32::MAX;
const NEVER: u32 = u32::MAX - 1;
static SLOT: AtomicU32 = AtomicU32::new(UNKNOWN);
static AT_THE_END: AtomicU32 = AtomicU32::new(UNKNOWN);

#[inline(always)]
fn stock() -> *mut Stock {
    let slot = SLOT.load(Ordering::Relaxed);
    if slot < QUICK_SLOTS {
        let own: *mut Stock;
        // SAFETY: this is where the values of a thread are, for as long as it runs.
        unsafe {
            std::arch::asm!("mov {}, gs:[0x1480 + {} * 8]", out(reg) own, in(reg) slot as u64, options(nostack, readonly, preserves_flags));
        }
        if !own.is_null() {
            return own;
        }
    }
    new_stock(slot)
}

/// The first time that a thread needs memory. Null if it cannot have a stock.
#[cold]
#[inline(never)]
fn new_stock(mut slot: u32) -> *mut Stock {
    static CHOOSES: AtomicBool = AtomicBool::new(false);
    if slot == NEVER {
        return null_mut();
    }
    // SAFETY: plain calls, and the memory is as large as needed.
    unsafe {
        if slot == UNKNOWN {
            if CHOOSES.swap(true, Ordering::AcqRel) {
                // Another thread is about to. Whatever this one gets from the system has to be known as such.
                while SLOT.load(Ordering::Acquire) == UNKNOWN {
                    std::hint::spin_loop();
                }
                return new_stock(SLOT.load(Ordering::Acquire));
            }
            AT_THE_END.store(FlsAlloc(Some(thread_ends)), Ordering::Release);
            slot = TlsAlloc();
            if slot >= QUICK_SLOTS {
                slot = NEVER;
            }
            SLOT.store(slot, Ordering::Release);
            if slot == NEVER {
                return null_mut();
            }
        }
        let new = System.alloc(Layout::new::<Stock>()).cast::<Stock>();
        if new.is_null() {
            std::process::abort();
        }
        new.write(Stock([Own { pile: EMPTY, other: null_mut() }; KINDS]));
        TlsSetValue(slot, new);
        FlsSetValue(AT_THE_END.load(Ordering::Acquire), new);
        new
    }
}

/// Gives what a thread had to the others. Piles that are not full are lost, which is not much.
unsafe extern "system" fn thread_ends(own: *mut Stock) {
    // Nobody needs it when the whole program ends.
    // SAFETY: it only answers.
    if own.is_null() || unsafe { RtlDllShutdownInProgress() } != 0 {
        return;
    }
    // SAFETY: the thread is still this one, and its stock is not used any more after this.
    unsafe {
        TlsSetValue(SLOT.load(Ordering::Acquire), null_mut());
        for (kind, own) in (*own).0.iter_mut().enumerate() {
            if !own.other.is_null() {
                give_back(kind, own.other);
            }
            while own.pile.count != 0 && own.pile.count < PILES[kind] {
                let missing = COMMON[kind].with(|_, rest| {
                    let size = SIZES[kind] as usize;
                    let piece = (rest.1 - rest.0 >= size).then_some(rest.0);
                    rest.0 += if piece.is_some() { size } else { 0 };
                    piece
                });
                let Some(piece) = missing.map(|p| p as *mut Piece) else { break };
                piece.write(Piece { next: own.pile.first, pile: null_mut() });
                own.pile = Pile { first: piece, count: own.pile.count + 1 };
            }
            if own.pile.count == PILES[kind] {
                give_back(kind, own.pile.first);
            }
        }
        System.dealloc(own.cast(), Layout::new::<Stock>());
    }
}

#[inline(always)]
fn is_kept(layout: &Layout) -> bool {
    layout.size() <= LARGEST && layout.align() <= ALIGNMENT
}

// SAFETY: pieces are at least as large as asked for, aligned to 16 bytes, and belong to one owner at a time. Which ones come from
// the system only depends on the layout, or on `NEVER`, which does not change once it is known.
unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_kept(&layout) {
            let own = stock();
            if !own.is_null() {
                let kind = kind_of(layout.size());
                let own = &mut (&mut (*own).0)[kind];
                let piece = own.pile.first;
                if piece.is_null() {
                    return refill(own, kind);
                }
                own.pile = Pile { first: (*piece).next, count: own.pile.count - 1 };
                return piece.cast();
            }
        }
        System.alloc(layout)
    }

    #[inline]
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if is_kept(&layout) {
            let own = stock();
            if !own.is_null() {
                let kind = kind_of(layout.size());
                let own = &mut (&mut (*own).0)[kind];
                if own.pile.count == PILES[kind] {
                    put_away(own, kind);
                }
                let piece = at.cast::<Piece>();
                (*piece).next = own.pile.first;
                own.pile = Pile { first: piece, count: own.pile.count + 1 };
                return;
            }
        }
        System.dealloc(at, layout);
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !is_kept(&layout) {
            return System.alloc_zeroed(layout);
        }
        let at = self.alloc(layout);
        if !at.is_null() {
            at.write_bytes(0, layout.size());
        }
        at
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, layout.align());
        match (is_kept(&layout), is_kept(&new)) {
            (false, false) => return System.realloc(at, layout, size),
            // There is room in the piece.
            (true, true) if kind_of(layout.size()) == kind_of(size) => return at,
            _ => {}
        }
        let to = self.alloc(new);
        if !to.is_null() {
            to.copy_from_nonoverlapping(at, layout.size().min(size));
            self.dealloc(at, layout);
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_are_large_enough() {
        for size in 1..=LARGEST {
            let kind = kind_of(size);
            assert!(SIZES[kind] as usize >= size, "{size}");
            assert!(kind == 0 || (SIZES[kind - 1] as usize) < size, "{size}");
        }
        assert_eq!(kind_of(LARGEST), KINDS - 1);
        assert_eq!(kind_of(0), 0);
        assert!(SIZES.iter().all(|s| s % 16 == 0));
    }

    /// Some threads make pieces and others drop them, all with contents that nobody else may touch.
    #[test]
    fn nobody_shares_a_piece() {
        const ROUNDS: usize = 60_000;
        std::thread::scope(|scope| {
            for id in 0..3u8 {
                let (send, receive) = std::sync::mpsc::sync_channel::<Vec<u8>>(500);
                scope.spawn(move || {
                    let mut old = Vec::new();
                    for i in 0..ROUNDS {
                        let size = 1 + (i * 7919 + id as usize * 31) % if i % 50 == 0 { 300_000 } else { 700 };
                        let mut data = vec![id ^ size as u8; size / 2 + 1];
                        data.resize(size, id ^ size as u8);
                        old.push(data);
                        if old.len() > 90 {
                            send.send(old.swap_remove(i * 31 % 90)).unwrap();
                        }
                    }
                });
                scope.spawn(move || {
                    for data in receive {
                        assert!(data.iter().all(|&v| v == id ^ data.len() as u8));
                    }
                });
            }
        });
        // Threads come and go.
        for _ in 0..200 {
            std::thread::spawn(|| std::hint::black_box((0..300).map(|i| vec![0u8; i]).collect::<Vec<_>>())).join().unwrap();
        }
        assert!(vec![0u8; 5000].iter().chain(&vec![0u8; 400_000]).all(|&v| v == 0));
    }
}
