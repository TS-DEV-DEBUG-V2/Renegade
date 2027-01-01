// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/turn.rs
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

//! Whose turn is next among threads that are equally important.
//!
//! As on the console, such threads do not interrupt each other: one goes on until it waits for something or lets the others
//! go first, and keeps its place if a more important one comes in between. Programs count on it, and may lose track of what
//! they do if two threads of one core take turns in the middle of something. Only the least important ones share time.

use crate::Process;

/// Threads with this priority or a higher number share their core by time.
const SHARES_TIME: u32 = 59;

impl Process {
    /// Puts a thread behind all others that are as important.
    pub(crate) fn line_up(&mut self, thread: usize) {
        self.turns += 1;
        self.threads[thread].place = self.turns;
    }

    /// The running thread worked for a whole slice.
    pub(crate) fn slice_is_over(&mut self) {
        if self.threads[self.current].effective >= SHARES_TIME {
            self.line_up(self.current);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{EngineKind, Process, State};

    fn threads(priorities: &[u32]) -> Process {
        let mut p = Process::new(EngineKind::Interpreter, crate::Width::Large).unwrap();
        for (i, &priority) in priorities.iter().enumerate() {
            p.create_thread(0, 0, 0, priority, 0);
            p.threads[i].state = State::Ready;
            p.line_up(i);
        }
        p
    }

    #[test]
    fn equals_wait_until_a_thread_lets_them() {
        let mut p = threads(&[44, 44, 40, 59, 59]);
        let next = |p: &mut Process| p.next_thread(0).unwrap();
        p.threads[2].paused = true;
        assert_eq!((next(&mut p), next(&mut p)), (0, 0));
        // A more important one comes in between, and the first keeps its place.
        p.threads[2].paused = false;
        assert_eq!(next(&mut p), 2);
        p.threads[2].paused = true;
        assert_eq!(next(&mut p), 0);
        p.current = 0;
        p.slice_is_over();
        assert_eq!(next(&mut p), 0);
        p.sleep(0);
        assert_eq!(next(&mut p), 1);
        // Those that share time change places.
        (p.threads[0].paused, p.threads[1].paused) = (true, true);
        assert_eq!(next(&mut p), 3);
        p.current = 3;
        p.slice_is_over();
        assert_eq!(next(&mut p), 4);
    }
}
