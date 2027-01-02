// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/more_tests.rs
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

//! More translated programs: jumps by a table, rare instructions, and what compilers of the host do not take.

use super::tests::check;
use super::*;

pub(super) const DONE: u64 = 0xe300_0000_0007_000f;
const NOTHING: u64 = 0x50b0_0000_0007_0f00;
pub(super) const GUARD: u64 = 7 << 16;

/// Where the instruction with this number is, in bytes.
fn place(i: u64) -> u64 {
    (i + i / 3 + 1) * 8
}

fn jump(kind: u64, from: u64, to: u64) -> u64 {
    kind << 48 | GUARD | 15 | ((place(to) as i64 - place(from) as i64 - 8) as u64 & 0xff_ffff) << 20
}

pub(super) fn run(stage: Stage, code: &[u64]) -> Result<String, String> {
    let mut words = vec![0u64; HEADER_SIZE / 8];
    for three in code.chunks(3) {
        words.push(0);
        words.extend_from_slice(three);
    }
    let shader = translate(stage, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>())?;
    let other = Shader { body: EXIT.into(), ..Default::default() };
    let purpose = Purpose { textures: vec![Kind::Float; shader.textures.len()], ..Default::default() };
    let wgsl = if stage == Stage::Vertex { link(&shader, &other, &purpose) } else { link(&other, &shader, &purpose) }.wgsl;
    check(&wgsl);
    Ok(wgsl)
}

#[test]
fn discarded_integer_result_still_sets_flags() {
    // Count the bits in a register and discard the count.
    let count = 0x5c08_8000_0000_00ff | GUARD | 2 << 20;
    let wgsl = run(Stage::Vertex, &[count, DONE]).unwrap();
    assert!(wgsl.contains("let v = countOneBits(r2);"));
    assert!(wgsl.contains("none = v == 0u; negative = v >> 31u != 0u;"));
    assert!(!wgsl.contains("none = 0u == 0u;"));
}

#[test]
fn switches_find_their_cases() {
    const BREAK: u64 = 0xe340_0000_0007_000f;
    let number = |r: u64, v: u64| 0x0100_0000_0007_f000 | v << 20 | r;
    let switch = 0xe250 << 48 | GUARD | 15 | 5 << 8;
    // A place where all meet, the jump, three cases, and the end.
    let code = [jump(0xe2a0, 0, 8), switch, number(0, 1), BREAK, number(0, 2), BREAK, number(0, 3), BREAK, DONE];
    let wgsl = run(Stage::Vertex, &code).unwrap();
    let word = |i: u64| HEADER_SIZE as u64 / 8 + place(i) / 8;
    let cases = [2, 4, 6, 8].map(|i| format!("pc != {}u", word(i))).join(" && ");
    assert!(wgsl.contains(&format!("if ({cases})")), "{cases}\n{wgsl}");
    for value in 1..=3 {
        assert!(wgsl.contains(&format!("r0 = {value:#x}u;")), "{wgsl}");
    }
    assert!(wgsl.contains(&format!("pc = u32(bitcast<i32>(r5) + {}i) / 8u;", (word(1) + 1) * 8)), "{wgsl}");
    // Only if a predicate holds.
    let maybe = switch & !GUARD | 1 << 16;
    run(Stage::Vertex, &[jump(0xe2a0, 0, 5), maybe, number(0, 1), BREAK, NOTHING, DONE]).unwrap();
}

#[test]
fn rare_instructions_are_valid() {
    let registers = 3 << 20 | 2 << 8 | 1;
    let codes: &[(u64, &str)] = &[
        (0x1400 << 48 | 4 << 53 | 0x1234 << 20 | 2 << 8 | 1, "((r2 << 4u) + 0x1234u)"),
        (0x5088 << 48 | 1 << 12 | 2 << 29 | 7 << 39 | 1, "(p1 && p2)"),
        (0x5098 << 48 | 10 << 8 | 7 << 39 | 1 << 44 | 1, "0x3f800000u"),
        (0x5ce8 << 48 | registers, "u32(p6) << 6u"),
        (0x38e8 << 48 | 0x7f << 20 | 1 << 41 | 2 << 8 | 1, "<< 8u"),
        (0x38e8 << 48 | 1 << 40 | 0x7f << 20 | 2 << 8 | 1, "u32(carry)"),
        (0x5cf0 << 48 | registers, "p6 = select(p6"),
        (0x38f0 << 48 | 1 << 40 | 0x7 << 20 | 2 << 8, "negative = select"),
        (0x50d8 << 48 | 1 << 39 | 2 << 45 | 1, "p2 = c;"),
        (0xefe8 << 48 | 1 << 31 | 7 << 45 | 1, "r1 = 1u;"),
        // Between small floats and whole numbers.
        (0x5cb8 << 48 | 1 << 8 | 2 << 10 | 3 << 20 | 1, "pack2x16float(vec2f(f32(r3), 0.0))"),
        (0x5cb0 << 48 | 2 << 8 | 1 << 10 | 1 << 12 | 1 << 41 | 3 << 20 | 1, "unpack2x16float(r3)[1]"),
        (0x5ca8 << 48 | 1 << 8 | 1 << 10 | 3 << 20 | 1, "pack2x16float(vec2f(unpack2x16float(r3)[0]"),
        // The level of a texture.
        (0xdf58 << 48 | 5 << 36 | 3 << 31 | 2 << 28 | 2 << 8 | 0, "dpdx(place)"),
    ];
    for &(w, part) in codes {
        let wgsl = run(Stage::Fragment, &[w | GUARD, DONE]).unwrap_or_else(|e| panic!("{w:x}: {e}"));
        assert!(wgsl.contains(part), "{w:x} has no {part}\n{wgsl}");
    }
}

/// Threads of a compute program see no others.
#[test]
fn threads_are_alone() {
    let codes: &[(u64, &str)] = &[
        // The value of r7 in thread r18, with p7 and with p2 for whether there is one.
        (0xef17_007c_2127_070b, "r11 = r7;"),
        (0xef12_007c_2127_070b, "p2 = r18 == 0u;"),
        // All threads that are below this one, or this one itself.
        (0xf0c8_0000_0397_0015, "r21 = 0u;"),
        (0xf0c8_0000_0387_0015, "r21 = 1u;"),
    ];
    for &(w, part) in codes {
        let wgsl = run(Stage::Compute, &[w, DONE]).unwrap_or_else(|e| panic!("{w:x}: {e}"));
        assert!(wgsl.contains(part), "{w:x} has no {part}\n{wgsl}");
    }
}

/// The older compiler of DirectX folds these into instructions that cannot have them, and gives up.
#[test]
fn no_float_is_made_positive_by_the_host() {
    // Every operation of two floats and of one, with the bits that make their operands positive.
    let two = [0x5c58u64, 0x5c60, 0x5bb0, 0x5800, 0x5ca8, 0x5cb0];
    let positive = 1u64 << 46 | 1 << 49 | 1 << 54 | 1 << 44 | 1 << 7;
    let mut codes: Vec<u64> = two.iter().map(|top| top << 48 | positive | 2 << 8 | 2 << 10 | 3 << 20).collect();
    codes.extend([0, 1, 2, 3, 4, 5, 8].map(|kind| 0x5080 << 48 | 1 << 46 | kind << 20 | 2 << 8));
    for w in codes {
        if let Ok(wgsl) = run(Stage::Vertex, &[w | GUARD, DONE]) {
            assert!(!wgsl.contains("abs(bitcast<f32>") && !wgsl.contains("abs(("), "{w:x}\n{wgsl}");
        }
    }
}
