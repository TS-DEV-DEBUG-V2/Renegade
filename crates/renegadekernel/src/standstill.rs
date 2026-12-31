// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/standstill.rs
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

//! What all threads of a program wait for. When a program stops to draw, this is where to look first.

use std::collections::BTreeMap;

use crate::{Process, State, Thread};

/// Enough to see through the functions of the system, which always come first.
const CALLS: usize = 7;

impl Process {
    /// One line for each kind of wait, with the threads that are in it. Threads that ended are left out.
    pub fn standstill(&self) -> Vec<String> {
        let mut same: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (number, thread) in self.threads.iter().enumerate() {
            if thread.state != State::Dead {
                same.entry(self.wait(thread)).or_default().push(number);
            }
        }
        let mut all: Vec<_> = same.into_iter().collect();
        all.sort_by_key(|(_, threads)| threads[0]);
        let line = |(wait, threads): (String, Vec<usize>)| {
            let threads: Vec<_> = threads.iter().map(usize::to_string).collect();
            format!("Thread {}: {wait}", threads.join(", "))
        };
        all.into_iter().map(line).collect()
    }

    fn wait(&self, thread: &Thread) -> String {
        let what = match &thread.state {
            _ if thread.running => return "runs".into(),
            State::WaitingObjects(objects) => format!("waits for {objects:?}"),
            State::WaitingLock { mutex, owner, .. } => format!("waits for the lock at {mutex:#x}, which thread {owner} has"),
            State::WaitingCondition { condition, .. } => format!("waits for the condition at {condition:#x}"),
            State::WaitingAddress(at) => format!("waits for a change at {at:#x}"),
            State::Ready if thread.paused => "is paused".into(),
            state => format!("{state:?}"),
        };
        let what = if thread.deadline.is_some() { what + " for some time" } else { what };
        let calls: Vec<_> = self.callers(&thread.cpu).take(CALLS).map(|at| self.locate(at)).collect();
        format!("{what}, called from {}", calls.join(", "))
    }
}
