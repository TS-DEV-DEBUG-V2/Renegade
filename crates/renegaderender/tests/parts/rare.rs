// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/rare.rs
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

//! Jumps by a table and instructions that few programs have, with results from the GPU itself.

use super::stages::machine;
use super::*;

const ALWAYS: u64 = 7 << 16;
/// Instructions of the test come after three that load the operands into r4 to r6. Results are in r8.
const FIRST: u64 = 3;

fn place(i: u64) -> u64 {
    (i + i / 3 + 1) * 8
}

fn number(r: u64, v: u64) -> u64 {
    0x0100_0000_0007_f000 | v << 20 | r
}

#[test]
fn switches_go_to_the_right_case() {
    const BREAK: u64 = 0xe340_0000_0007_000f;
    const NOTHING: u64 = 0x50b0_0000_0007_0f00;
    let Some(mut m) = machine() else { return };
    let meet = 0xe2a0 << 48 | ALWAYS | (place(FIRST + 8) - place(FIRST) - 8) << 20;
    let switch = 0xe250 << 48 | ALWAYS | 15 | 5 << 8;
    let code = [meet, switch, number(8, 11), BREAK, number(8, 22), BREAK, number(8, 33), BREAK, NOTHING];
    for (case, result) in [(2, 11), (4, 22), (6, 33)] {
        let by = place(FIRST + case) - place(FIRST + 1) - 8;
        assert_eq!(run_fragment(&mut m, &code, [0, by as u32, 0]), result, "case {case}");
    }
}

#[test]
fn rare_instructions_work() {
    let Some(mut m) = machine() else { return };
    let half = |v: f32| match v {
        1.5 => 0x3e00,
        _ => 0xc000,
    };
    // r8 = r4 op r5.
    const OPERANDS: u64 = ALWAYS | 5 << 20 | 4 << 8 | 8;
    const FROM: u64 = ALWAYS | 5 << 20 | 8;
    // Puts the bits of r4 into the predicates, and takes them out again over r5.
    let to_predicates = 0x38f0 << 48 | ALWAYS | 0x7f << 20 | 4 << 8;
    let from_predicates = |mask: u64, byte: u64| 0x38e8 << 48 | ALWAYS | mask << 20 | byte << 41 | 5 << 8 | 8;
    let cases: &[(&str, &[u64], [u32; 3], u32)] = &[
        ("shift and add 32 bits", &[0x1400 << 48 | ALWAYS | 4 << 53 | 0x1234 << 20 | 4 << 8 | 8], [3, 0, 0], 0x1264),
        ("predicates", &[to_predicates, from_predicates(0x7f, 0)], [0x55, 0, 0], 0x55),
        ("some predicates", &[to_predicates, from_predicates(0xf, 0)], [0x55, 0x1230, 0], 0x1235),
        ("predicates higher up", &[to_predicates, from_predicates(0x7f, 1)], [0x2a, 0xff_ffff, 0], 0xff_aaff),
        ("both", &[to_predicates, 0x5088 << 48 | ALWAYS | 1 << 12 | 2 << 29 | 7 << 39 | 8], [0b110, 0, 0], 0xff_ffff),
        ("not both", &[to_predicates, 0x5088 << 48 | ALWAYS | 1 << 12 | 2 << 29 | 7 << 39 | 8], [0b010, 0, 0], 0),
        ("whole to small", &[0x5cb8 << 48 | FROM | 1 << 8 | 2 << 10 | 1 << 13], [0, -2i32 as u32, 0], half(-2.0)),
        ("small to whole", &[0x5cb0 << 48 | FROM | 2 << 8 | 1 << 10 | 1 << 12 | 1 << 41], [0, half(1.5) << 16, 0], 2),
        ("small to small", &[0x5ca8 << 48 | FROM | 1 << 8 | 1 << 10 | 1 << 45], [0, 0x4000, 0], half(-2.0)),
        ("byte of a constant", &[0xef91 << 48 | ALWAYS | 5 << 20 | 4 << 8 | 8], [1, 0x00f0_0000, 0], 0xff_fff0),
        ("half of a constant", &[0xef92 << 48 | ALWAYS | 4 << 20 | 4 << 8 | 8], [2, 0x9876_0000, 0], 0x9876),
        ("samples", &[0xefe8 << 48 | OPERANDS | 1 << 31 | 7 << 45], [0, 0, 0], 1),
    ];
    let mut wrong = Vec::new();
    for (name, code, operands, result) in cases {
        let got = run_fragment(&mut m, code, *operands);
        if got != result & 0xff_ffff {
            wrong.push(format!("{name}: {got:#x} instead of {result:#x}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
