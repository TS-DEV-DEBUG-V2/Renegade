// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/places.rs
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


//! Where things are in a program's memory. Programs with 32-bit addresses have less room, and get everything below 4 GB.

const PAGE: u64 = 0x1000;

/// How many bits the addresses of a program have.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Width {
    #[default]
    Large,
    Small,
    /// The same, with the room that is kept for aliases given to the heap.
    SmallWithMoreHeap,
}

/// Addresses, and addresses with sizes.
#[derive(Debug)]
pub struct Places {
    pub code: u64,
    /// What each thread has for itself, one page after the other.
    pub threads: u64,
    pub main_stack_top: u64,
    /// Where homebrew and functions of a program that nobody called return to. Nothing is mapped there.
    pub nowhere: u64,
    pub alias: (u64, u64),
    pub heap: (u64, u64),
    pub stacks: (u64, u64),
    /// All that may be used.
    pub whole: (u64, u64),
}

impl Places {
    /// Where a program would find out about its own faults, and leaves what is known about them. Nothing else is in this part
    /// of the first thread's page.
    pub fn exceptions(&self) -> u64 {
        self.threads + 0x800
    }

    /// What a program is told that it may have in all. Some take everything that is left of it as their heap.
    pub fn most_memory(&self) -> u64 {
        crate::TOTAL_MEMORY.min(self.heap.1)
    }
}

pub const LARGE: Places = Places {
    code: 0x71_0000_0000,
    threads: 0x38_0000_0000,
    main_stack_top: 0x39_0000_0000,
    nowhere: 0x7f_ffff_f000,
    alias: (0x10_0000_0000, 0x10_0000_0000),
    heap: (0x20_0000_0000, 0x1_8000_0000),
    stacks: (0x30_0000_0000, 0x8000_0000),
    whole: (0x800_0000, (1 << 39) - 0x800_0000),
};

/// Code, stacks and threads share the first gigabyte.
const SMALL: Places = Places {
    code: 0x20_0000,
    threads: 0x3800_0000,
    main_stack_top: 0x3000_0000,
    nowhere: 0xffff_0000,
    alias: (0x4000_0000, 0x4000_0000),
    heap: (0x8000_0000, 0x4000_0000),
    stacks: (0x3000_0000 + PAGE, 0x800_0000 - PAGE),
    whole: (0x20_0000, 0xffe0_0000),
};

const SMALL_WITH_MORE_HEAP: Places =
    Places { alias: (0x4000_0000, 0), heap: (0x4000_0000, 0x8000_0000), ..SMALL };

impl Width {
    pub fn is_small(self) -> bool {
        self != Width::Large
    }

    pub fn places(self) -> &'static Places {
        match self {
            Width::Large => &LARGE,
            Width::Small => &SMALL,
            Width::SmallWithMoreHeap => &SMALL_WITH_MORE_HEAP,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_overlaps() {
        const MOST_THREADS: u64 = 800;
        const LARGEST_STACK: u64 = 0x200_0000;
        for width in [Width::Large, Width::Small, Width::SmallWithMoreHeap] {
            let p = width.places();
            let mut all = vec![
                (p.threads, MOST_THREADS * PAGE),
                (p.main_stack_top - LARGEST_STACK, LARGEST_STACK),
                p.alias,
                p.heap,
                p.stacks,
                (p.code, 0x800_0000),
                (p.nowhere, PAGE),
            ];
            all.sort();
            assert!(all.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0), "{width:?}: {all:x?}");
            let end = p.whole.0 + p.whole.1;
            assert!(all.iter().all(|r| r.0 >= p.whole.0 && r.0 + r.1 <= end), "{width:?}");
            assert!(!width.is_small() || end <= 1 << 32);
            assert!(p.most_memory() <= p.heap.1);
        }
    }
}
