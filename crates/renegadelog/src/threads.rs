// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadelog/src/threads.rs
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

//! Where the threads of the emulator should run. Most processors have two halves in each core that share almost everything,
//! and a game becomes much slower if two busy threads end up in the same one while another core has nothing to do.

/// What a thread does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Reads what the program wants to have drawn. Usually the busiest one.
    Commands,
    /// Goes ahead of that one.
    Reader,
    /// Hands it to the host.
    Renderer,
    /// Runs one of the guest's cores.
    Core(usize),
    /// Should not be in anybody's way.
    Background,
}

/// The half of a core that a thread would like, with this many cores that have two halves each.
fn place(role: Role, cores: usize) -> Option<usize> {
    const LEAST: usize = 3;
    if cores < LEAST {
        return None;
    }
    let half = |core: usize, second: bool| core % cores * 2 + second as usize;
    match role {
        Role::Commands => Some(half(cores - 1, false)),
        Role::Renderer => Some(half(cores - 2, false)),
        // The first ones get what is left, and the others go next to threads that are not as busy as the very first one.
        Role::Core(i) if i < cores - 2 => Some(half(i, false)),
        Role::Core(i) => Some(half([1, 2, 0][(i - (cores - 2)) % 3], true)),
        // Next to the first one, if nobody else is there.
        Role::Reader if cores > LEAST => Some(half(0, true)),
        Role::Reader | Role::Background => None,
    }
}

/// Tells the host what the current thread does. It may still run it anywhere else. Saying it again costs nothing.
#[cfg(windows)]
pub fn set(role: Role) {
    thread_local! {
        static KNOWN: std::cell::Cell<Option<Role>> = const { std::cell::Cell::new(None) };
    }
    if KNOWN.replace(Some(role)) == Some(role) {
        return;
    }
    if crate::often::is_on() {
        crate::busy::add(role);
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadIdealProcessor(thread: isize, processor: u32) -> u32;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        fn GetLogicalProcessorInformation(out: *mut Entry, size: *mut u32) -> i32;
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Entry {
        mask: usize,
        relation: u32,
        rest: [u64; 2],
    }

    /// How many cores have two halves, if all do and they are numbered one after the other.
    fn pairs() -> Option<usize> {
        const CORE: u32 = 0;
        let mut entries = [Entry::default(); 256];
        let mut size = std::mem::size_of_val(&entries) as u32;
        // SAFETY: the buffer has this size.
        if unsafe { GetLogicalProcessorInformation(entries.as_mut_ptr(), &mut size) } == 0 {
            return None;
        }
        let count = size as usize / std::mem::size_of::<Entry>();
        let mut cores: Vec<usize> = entries[..count].iter().filter(|e| e.relation == CORE).map(|e| e.mask).collect();
        cores.sort();
        let is_pair = |(i, mask): (usize, &usize)| i < 32 && *mask == 3 << (i * 2);
        cores.iter().enumerate().all(is_pair).then_some(cores.len())
    }

    static PAIRS: std::sync::LazyLock<Option<usize>> = std::sync::LazyLock::new(pairs);
    const ABOVE_NORMAL: i32 = 1;
    const BELOW_NORMAL: i32 = -1;
    let priority = match role {
        Role::Commands | Role::Reader | Role::Renderer => ABOVE_NORMAL,
        Role::Core(_) => 0,
        Role::Background => BELOW_NORMAL,
    };
    // SAFETY: these only change the current thread, and do nothing if they fail.
    unsafe {
        SetThreadPriority(GetCurrentThread(), priority);
        if let Some(place) = PAIRS.and_then(|cores| place(role, cores)) {
            SetThreadIdealProcessor(GetCurrentThread(), place as u32);
        }
    }
}

#[cfg(not(windows))]
pub fn set(_: Role) {}

#[test]
fn busy_threads_do_not_share_a_core() {
    for cores in 3..17 {
        let busy = [Role::Commands, Role::Renderer, Role::Core(0)].map(|r| place(r, cores).unwrap() / 2);
        assert!(busy[0] != busy[1] && busy[1] != busy[2] && busy[0] != busy[2], "{cores} cores");
        let all = (0..4).map(Role::Core).chain([Role::Commands, Role::Renderer]);
        let mut all: Vec<_> = all.map(|r| place(r, cores).unwrap()).collect();
        assert!(all.iter().all(|&p| p < cores * 2));
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 6, "{cores} cores");
    }
    assert_eq!(place(Role::Commands, 2), None);
}
