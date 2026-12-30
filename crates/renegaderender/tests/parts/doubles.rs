// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/doubles.rs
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

//! Floats of 64 bits on the GPU, compared with those of this computer.

use super::stages::machine;
use super::*;

const ALWAYS: u64 = 7 << 16;
/// Operands are in r4 to r9 and the result is in r16 and r17.
const OPERANDS: u64 = ALWAYS | 6 << 20 | 4 << 8 | 16;

/// Whether some instructions give the right results, for operands and what they should give.
fn wrong(m: &mut Machine, name: &str, code: &[u64], cases: &[([f64; 3], u64)]) -> Vec<String> {
    let load = |r: u64, word: u64| 0x4c98_0780_0007_0000 | word << 20 | r;
    let mut all: Vec<u64> = (0..6).map(|i| load(4 + i, 4 + i)).collect();
    all.extend_from_slice(code);
    // Nothing but zeros is left if both halves are right.
    let xor = |r: u64, word: u64| 0x4c40 << 48 | 7 << 48 | 2 << 41 | ALWAYS | word << 20 | r << 8 | r;
    all.extend([xor(16, 10), xor(17, 11), 0x5c40 << 48 | 7 << 48 | 1 << 41 | ALWAYS | 17 << 20 | 16 << 8 | 8]);
    let mut out = Vec::new();
    // Draws that do not happen leave zeros as well, so every program first has to notice a wrong result.
    let (operands, result) = cases[1];
    for (operands, result, is_right) in
        [(operands, result ^ 1, false), (operands, result ^ 1 << 40, false)].into_iter().chain(cases.iter().map(|c| (c.0, c.1, true)))
    {
        let words: Vec<u8> = operands.iter().map(|v| v.to_bits()).chain([result]).flat_map(u64::to_le_bytes).collect();
        m.write(CONSTANTS + 16, &words);
        let difference = run_fragment(m, &all, [0; 3]);
        if !is_right {
            assert_ne!(difference, 0, "{name} does not run");
        } else if difference != 0 {
            out.push(format!("{name} {operands:?} should be {:?}, {result:#x}, off by {difference:#x}", f64::from_bits(result)));
        }
    }
    out
}

fn numbers() -> Vec<f64> {
    let mut state = 0x1234_5678_9abc_def1u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        // Without the largest and smallest exponents.
        f64::from_bits(state & 0x800f_ffff_ffff_ffff | (1023 - 40 + (state >> 52) % 80) << 52)
    };
    let mut all = vec![0.0, 1.0, -1.0, 0.5, 1.5, -2.5, 3.0, 1.0 / 3.0, 1e300, -1e-300, 4503599627370497.0, f64::INFINITY];
    all.extend((0..28).map(|_| random()));
    all
}

#[test]
fn doubles_are_those_of_the_computer() {
    let Some(mut m) = machine() else { return };
    let all = numbers();
    let mut threes: Vec<[f64; 3]> = (0..60).map(|i| [all[i % 40], all[(i * 7 + 3) % 40], all[(i * 11 + 5) % 40]]).collect();
    // Numbers of almost the same size, where everything depends on the last bits.
    for i in 12..30 {
        let next = f64::from_bits(all[i].to_bits() ^ 5);
        threes.push([all[i], -next, all[i]]);
        threes.push([next, all[i] * f64::EPSILON / 2.0, 1.0]);
    }
    let bits = |v: f64| if v.is_nan() { 0x7ff8 << 48 } else { v.to_bits() };
    let cases = |f: &dyn Fn([f64; 3]) -> f64| -> Vec<([f64; 3], u64)> { threes.iter().map(|&t| (t, bits(f(t)))).collect() };
    let mut bad = Vec::new();
    bad.extend(wrong(&mut m, "add", &[0x5c70 << 48 | OPERANDS], &cases(&|[a, b, _]| a + b)));
    bad.extend(wrong(&mut m, "subtract", &[0x5c70 << 48 | 1 << 45 | OPERANDS], &cases(&|[a, b, _]| a - b)));
    bad.extend(wrong(&mut m, "multiply", &[0x5c80 << 48 | OPERANDS], &cases(&|[a, b, _]| a * b)));
    bad.extend(wrong(&mut m, "both", &[0x5b70 << 48 | 8 << 39 | OPERANDS], &cases(&|[a, b, c]| a * b + c)));
    bad.extend(wrong(&mut m, "least", &[0x5c50 << 48 | 7 << 39 | OPERANDS], &cases(&|[a, b, _]| if a < b { a } else { b })));
    // Less than, into a register.
    let less = [0x5900 << 48 | 1 << 48 | 7 << 39 | OPERANDS, 0x0100_0000_0007_f000 | 17];
    let yes = |t: &[f64; 3]| if t[0] < t[1] { 0xffff_ffff } else { 0 };
    bad.extend(wrong(&mut m, "less", &less, &threes.iter().map(|t| (*t, yes(t))).collect::<Vec<_>>()));
    // To a float and back, and to whole numbers and back.
    let from_first = ALWAYS | 4 << 20 | 16;
    let to_float = [0x5ca8 << 48 | from_first | 2 << 8 | 3 << 10, 0x5ca8 << 48 | ALWAYS | 16 << 20 | 16 | 3 << 8 | 2 << 10];
    bad.extend(wrong(&mut m, "float", &to_float, &cases(&|[a, _, _]| {
        let small = a as f32;
        if small.is_subnormal() { 0f32.copysign(small) as f64 } else { small as f64 }
    })));
    for (way, name) in ["nearest", "floor", "ceil", "trunc"].into_iter().enumerate() {
        let round = |v: f64| match way {
            0 => v.round_ties_even(),
            1 => v.floor(),
            2 => v.ceil(),
            _ => v.trunc(),
        };
        let code = [0x5cb0 << 48 | from_first | 2 << 8 | 3 << 10 | 1 << 12 | (way as u64) << 39, 0x0100_0000_0007_f000 | 17];
        let whole = |t: &[f64; 3]| (*t, round(t[0]) as i32 as u32 as u64);
        bad.extend(wrong(&mut m, name, &code, &threes.iter().map(whole).collect::<Vec<_>>()));
        let code = [0x5ca8 << 48 | from_first | 3 << 8 | 3 << 10 | (8 + way as u64) << 39];
        bad.extend(wrong(&mut m, name, &code, &cases(&|[a, _, _]| round(a))));
    }
    let code = [0x5cb8 << 48 | from_first | 3 << 8 | 2 << 10 | 1 << 13];
    let from_low = |t: &[f64; 3]| (*t, (t[0].to_bits() as u32 as i32 as f64).to_bits());
    bad.extend(wrong(&mut m, "from whole", &code, &threes.iter().map(from_low).collect::<Vec<_>>()));
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad[..bad.len().min(20)].join("\n"));
}

/// The first guess for 1 / x, which programs then make better.
#[test]
fn reciprocals_of_doubles_are_close() {
    let Some(mut m) = machine() else { return };
    let load = |r: u64, word: u64| 0x4c98_0780_0007_0000 | word << 20 | r;
    for (function, f) in [(6u64, (|v| 1.0 / v) as fn(f64) -> f64), (7, |v: f64| 1.0 / v.sqrt())] {
        for v in [1.0, 2.0, 3.0, 0.7, 1234.5, 1e200, 1e-200] {
            m.write(CONSTANTS + 16, &f64::to_bits(v).to_le_bytes());
            let code = [load(5, 5), 0x5080 << 48 | function << 20 | ALWAYS | 5 << 8 | 8];
            // Only the lower 24 bits are seen, which have the start of the fraction.
            let (got, right) = (run_fragment(&mut m, &code, [0; 3]), (f(v).to_bits() >> 32) as u32 & 0xff_ffff);
            assert!(got.abs_diff(right) <= 2, "function {function} of {v}: {got:#x} instead of {right:#x}");
        }
    }
}
