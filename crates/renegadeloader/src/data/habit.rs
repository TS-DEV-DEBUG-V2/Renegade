// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/data/habit.rs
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

//! Remembers which parts of its data a game reads, and in which order. The next time they are fetched from the disk before the
//! game asks, so that it does not have to wait for them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::Data;

/// Parts have this many bytes.
const PART: u64 = 1 << 20;
/// More than this is neither remembered nor fetched. The host only keeps it as long as nobody else needs the memory.
const MOST_PARTS: usize = 1024;

pub struct Habit {
    file: PathBuf,
    size: u64,
    /// What was read the last time, in order.
    before: Vec<u32>,
    now: Mutex<(HashSet<u32>, Vec<u32>)>,
    /// How many reads of the game are not done yet. They go first.
    reading: AtomicUsize,
    is_over: AtomicBool,
}

impl Habit {
    /// Data of another size is of another version, for which nothing is known.
    pub fn open(file: &Path, size: u64) -> Habit {
        let known = std::fs::read(file).unwrap_or_default();
        let mut numbers = known.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let is_same = numbers.next() == Some(size as u32) && numbers.next() == Some((size >> 32) as u32);
        let before = numbers.filter(|&n| is_same && n as u64 * PART < size).take(MOST_PARTS).collect();
        Habit {
            file: file.to_owned(),
            size,
            before,
            now: Mutex::default(),
            reading: AtomicUsize::new(0),
            is_over: AtomicBool::new(false),
        }
    }

    pub fn note(&self, at: u64, size: usize) {
        let last = (at + (size as u64).max(1) - 1) / PART;
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        for part in at / PART..=last {
            if now.1.len() < MOST_PARTS && now.0.insert(part as u32) {
                now.1.push(part as u32);
            }
        }
    }

    pub fn begin(&self) {
        self.reading.fetch_add(1, Ordering::Relaxed);
    }

    pub fn end(&self) {
        self.reading.fetch_sub(1, Ordering::Relaxed);
    }

    /// What was read now, and then what only was read before.
    fn all(&self) -> Vec<u32> {
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        let old = self.before.iter().filter(|n| !now.0.contains(n));
        now.1.iter().chain(old).copied().take(MOST_PARTS).collect()
    }

    fn save(&self) -> std::io::Result<()> {
        let all = self.all();
        if all == self.before {
            return Ok(());
        }
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let bytes = [self.size as u32, (self.size >> 32) as u32].into_iter().chain(all).flat_map(u32::to_le_bytes);
        std::fs::write(&self.file, bytes.collect::<Vec<u8>>())
    }

    /// Nothing has to be fetched any more. Keeps what was read.
    pub fn finish(&self) {
        if !self.is_over.swap(true, Ordering::Relaxed) {
            if let Err(error) = self.save() {
                renegadelog::debug!(Files, "What the game reads is not remembered: {error}");
            }
        }
    }
}

impl Drop for Habit {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Fetches what was read the last time, on a thread of its own.
pub fn fetch(data: &Arc<Data>) {
    const REST: Duration = Duration::from_millis(1);
    let Some(count) = data.habit.get().map(|h| h.before.len()).filter(|&n| n != 0) else { return };
    // It must not keep the data once nobody else has it.
    let weak = Arc::downgrade(data);
    let work = move || {
        let (start, mut piece) = (Instant::now(), vec![0; PART as usize]);
        for i in 0..count {
            let Some(data) = weak.upgrade() else { return };
            let Some(habit) = data.habit.get() else { return };
            while habit.reading.load(Ordering::Relaxed) != 0 && !habit.is_over.load(Ordering::Relaxed) {
                std::thread::sleep(REST);
            }
            if habit.is_over.load(Ordering::Relaxed) {
                return;
            }
            let at = habit.before[i] as u64 * PART;
            let size = (data.size - at).min(PART) as usize;
            if data.read_parts(at, &mut piece[..size]).is_err() {
                return;
            }
        }
        renegadelog::debug!(Files, "Fetched {count} MB that the game read the last time, in {} ms", start.elapsed().as_millis());
    };
    // Without it, the game only waits longer.
    let _ = std::thread::Builder::new().name("fetch".into()).spawn(work);
}

#[test]
fn what_was_read_is_known_the_next_time() {
    let folder = std::env::temp_dir().join(format!("renegade habit {}", std::process::id()));
    let (file, size) = (folder.join("inner").join("game"), 10 * PART);
    let habit = Habit::open(&file, size);
    assert!(habit.before.is_empty());
    habit.note(5 * PART + 7, 10);
    habit.note(PART - 1, 2);
    habit.note(5 * PART, 1);
    drop(habit);
    let habit = Habit::open(&file, size);
    assert_eq!(habit.before, [5, 0, 1]);
    // What comes first now is first, and nothing is forgotten.
    habit.note(PART, 1);
    habit.note(9 * PART, 1);
    drop(habit);
    assert_eq!(Habit::open(&file, size).before, [1, 9, 5, 0]);
    assert!(Habit::open(&file, size + 1).before.is_empty(), "another version");
    std::fs::remove_dir_all(folder).unwrap();
}
