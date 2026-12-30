// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/merge.rs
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

//! Puts results of shaders in guest memory without touching what is around them. A buffer often has more in it than what
//! a shader writes, and the program may have changed the rest since the shader got it.

/// The parts of `new` that differ from `old`, in words, as starts and ends in bytes. Everything if there is no `old`.
pub fn changes(old: Option<&[u8]>, new: &[u8]) -> Vec<(usize, usize)> {
    const PIECE: usize = 256;
    const WORD: usize = 4;
    let Some(old) = old.filter(|old| old.len() == new.len()) else { return vec![(0, new.len())] };
    let mut parts: Vec<(usize, usize)> = Vec::new();
    for (i, (a, b)) in old.chunks(PIECE).zip(new.chunks(PIECE)).enumerate() {
        // Most of a buffer stays as it is.
        if a == b {
            continue;
        }
        for (k, (a, b)) in a.chunks(WORD).zip(b.chunks(WORD)).enumerate() {
            if a != b {
                let start = i * PIECE + k * WORD;
                match parts.last_mut() {
                    Some(last) if last.1 == start => last.1 = start + b.len(),
                    _ => parts.push((start, start + b.len())),
                }
            }
        }
    }
    parts
}

#[test]
fn only_changes_are_written() {
    let old = vec![7u8; 1000];
    let mut new = old.clone();
    assert!(changes(Some(&old), &new).is_empty());
    new[252..260].fill(1);
    new[999] = 2;
    assert_eq!(changes(Some(&old), &new), [(252, 260), (996, 1000)]);
    assert_eq!(changes(None, &new), [(0, 1000)]);
    assert_eq!(changes(Some(&old[1..]), &new), [(0, 1000)]);
}
