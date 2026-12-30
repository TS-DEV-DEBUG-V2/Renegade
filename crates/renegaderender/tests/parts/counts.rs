// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/counts.rs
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

//! Counting what can be seen.

use std::time::{Duration, Instant};

use super::stages::{machine, white_triangle};
use super::*;

const REPORTS: u64 = 0x4_8000;
const RESET: u32 = 0x54c;

fn count(m: &Machine, i: u64) -> u64 {
    let mut bytes = [0; 8];
    assert!(m.read(REPORTS + i * 16, &mut bytes));
    u64::from_le_bytes(bytes)
}

/// Reports say at first that everything was seen, and then the truth.
#[test]
fn hidden_draws_do_not_count() {
    let Some(mut m) = machine() else { return };
    let report = |i: u64| (0x6c0, vec![0, (REPORTS + i * 16) as u32, 0, 2 << 23 | 2]);
    let draw = [(0x586, vec![4]), (0x35d, vec![0, 3])];
    // An area of a single pixel where the triangle is not, and one where it is.
    let area = |x: u32, y: u32| (0x380, vec![1, x | (x + 1) << 16, y | (y + 1) << 16]);
    let (hidden, seen) = (area(SIDE - 2, 1), area(2, SIDE - 3));
    let mut before = vec![(0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]), (0x487, vec![1]), (0x674, vec![0x3c])];
    before.push((0x300, vec![SIDE << 16, SIDE << 16]));
    // The commands before the last draw are those of the test, so most of it comes in a second list.
    white_triangle(&mut m, &before);
    let mut channel = Channel::default();
    let mut send = |m: &mut Machine, all: &[(u32, Vec<u32>)]| {
        let mut words = Vec::new();
        for (method, values) in all {
            words.push(1 << 29 | (values.len() as u32) << 16 | method);
            words.extend_from_slice(values);
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        m.write(COMMANDS + 0x4000, &bytes);
        channel.run(m, Entry { at: COMMANDS + 0x4000, words: words.len() });
    };
    // This one has none of the state yet.
    let mut again = vec![0; 0x4000 / 4 * 4];
    assert!(m.read(COMMANDS, &mut again));
    let length = again.chunks_exact(4).rposition(|w| w != [0; 4]).map_or(0, |i| i + 1);
    let words = again.chunks_exact(4).take(length).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect::<Vec<_>>();
    let mut at = 0;
    let mut state = Vec::new();
    while at < words.len() {
        let (method, count) = (words[at] & 0x1fff, (words[at] >> 16 & 0x1fff) as usize);
        state.push((method, words[at + 1..at + 1 + count].to_vec()));
        at += 1 + count;
    }
    send(&mut m, &state);

    // The first report starts the counting.
    let mut all = vec![report(0), (RESET, vec![1]), hidden.clone()];
    all.extend(draw.clone());
    all.extend([report(1), seen]);
    all.extend(draw.clone());
    all.extend([report(2), (RESET, vec![1]), report(3), hidden]);
    all.extend(draw);
    all.push(report(4));
    send(&mut m, &all);
    let whole = (SIDE * SIDE) as u64;
    let start = Instant::now();
    while count(&m, 4) != 0 && start.elapsed() < Duration::from_secs(5) {
        // Shows what waits, as a program does with its pictures.
        let _ = m.renderer.image(TARGET);
        send(&mut m, &[(0x586, vec![4])]);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!([1, 2, 3, 4].map(|i| count(&m, i)), [0, whole, 0, 0]);
}
