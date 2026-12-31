// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/commands.rs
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

//! Reads what programs send to the GPU, on a thread of its own. It is ahead of the one that does the work, so that both
//! have about half of what there is to do.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, SyncSender};

use renegadecpu::mem::Memory;
use renegademaxwell::{Entry, Orders, Reader};

use super::gpu::{Job, Progress};

/// Words after which the other thread gets what there is, so that it can start early.
const ENOUGH: usize = 1 << 14;

/// Ends when the program drops its side, or when the other thread is gone.
pub(super) fn read(jobs: Receiver<Job>, next: SyncSender<Job>, memory: &Memory, progress: &Progress) {
    renegadelog::threads::set(renegadelog::threads::Role::Reader);
    let mut readers: HashMap<usize, Reader> = HashMap::new();
    let mut list = Vec::new();
    for job in jobs {
        let sent = match job {
            Job::Run { channel, space, entries, increment } => {
                let reader = readers.entry(channel).or_default();
                let mut orders = Orders::default();
                for entry in entries {
                    if progress.quit.load(Ordering::Relaxed) {
                        return;
                    }
                    let Entry { at, words } = Entry::from(entry);
                    list.resize(words * 4, 0);
                    if !space.walk(at, words * 4, |from, to, len| memory.read_behind(from, &mut list[to..to + len]).is_ok()) {
                        renegadelog::warn!(Gpu, "The GPU was given commands at {at:#x}, which is not mapped");
                        continue;
                    }
                    reader.read(at, &list, &mut orders);
                    if orders.size() >= ENOUGH {
                        let orders = std::mem::take(&mut orders);
                        if next.send(Job::Follow { channel, space: space.clone(), orders, end: None }).is_err() {
                            return;
                        }
                    }
                }
                next.send(Job::Follow { channel, space, orders, end: Some(increment) })
            }
            Job::Close(channel) => {
                readers.remove(&channel);
                next.send(Job::Close(channel))
            }
            Job::Keep(_, done) => next.send(Job::Keep(Some(readers.clone()), done)),
            Job::GoBack(stand, done) => {
                readers = stand.readers.clone();
                next.send(Job::GoBack(stand, done))
            }
            other => next.send(other),
        };
        if sent.is_err() {
            return;
        }
    }
}
