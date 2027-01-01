// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/endless.rs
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

//! Keeps loops from going on forever. One whose end never comes, such as one that counts up to something that is not there
//! yet, would stop the whole graphics card: the system then starts the driver anew, and everything that was drawn is lost.
//! A wrong pixel is much better.

use super::*;

/// How often a program can go back. Real ones stay far below.
const MOST: u32 = 1 << 16;

impl Translator<'_> {
    /// Starts the loop that a program with jumps back is in.
    pub(super) fn start_loop(&mut self) {
        self.emit(format_args!("var rounds = 0u;"));
        self.emit(format_args!("loop {{"));
        self.emit(format_args!("rounds += 1u; if (rounds > {MOST}u) {{ {EXIT} }}"));
    }
}

#[test]
fn a_loop_without_an_end_has_one() {
    use super::more_tests::run;
    // A jump to itself.
    let forever = 0xe240_0000_0007_000f | 0xff_fff8 << 20;
    let wgsl = run(Stage::Vertex, &[forever]).unwrap();
    let limit = format!("if (rounds > {MOST}u)");
    assert_eq!(wgsl.matches(&limit).count(), 1, "{wgsl}");
    // Nothing changes for programs that only go forward.
    let wgsl = run(Stage::Vertex, &[0xe300_0000_0007_000f]).unwrap();
    assert!(!wgsl.contains("rounds"), "{wgsl}");
}
