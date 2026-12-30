// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/patches.rs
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

//! Tessellation, and vertex programs of two parts.

use super::stages::{machine, number, sides, white_triangle, EXIT, GEOMETRY};
use super::*;

const ALWAYS: u64 = 7 << 16;
const LEFT: [bool; 4] = [false, true, false, true];
const RIGHT: [bool; 4] = [false, false, true, true];
const EVALUATION: u32 = 0x1800;

fn targets() -> Vec<(u32, Vec<u32>)> {
    vec![(0x200, vec![0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]), (0x487, vec![1]), (0x674, vec![0x3c])]
}

fn product(to: u64, a: u64, b: u64) -> u64 {
    0x5c68 << 48 | ALWAYS | b << 20 | a << 8 | to
}

/// to = a * b + c
fn joined(to: u64, a: u64, b: u64, c: u64) -> u64 {
    0x5980 << 48 | ALWAYS | c << 39 | b << 20 | a << 8 | to
}

#[test]
fn vertex_programs_of_two_parts() {
    let Some(mut m) = machine() else { return };
    // The first one turns the place around, and the second one uses it.
    let first = [attribute(false, 0, 0x80), 0x5c58_0000_0007_ff00 | 1 << 45, attribute(true, 0, 0x80), EXIT];
    m.write(CODE + GEOMETRY as u64, &shader(&[], &first));
    let mut before = targets();
    before.push((0x800, vec![1, GEOMETRY]));
    white_triangle(&mut m, &before);
    assert_eq!(sides(&mut m, TARGET, SIDE), RIGHT);
}

/// Patches without a control program, in all kinds of grids.
#[test]
fn grids_without_a_control_program() {
    let Some(mut m) = machine() else { return };
    let f = f32::to_bits;
    // The place in the patch, from -1 to 1.
    let two = number(8, f(2.0));
    let minus = number(9, f(-1.0));
    let coordinate = 0xefd8_ff80_0007_ff00 | 0x2f0 << 20 | 4;
    let code = [
        coordinate, two, minus, joined(0, 4, 8, 9), joined(1, 5, 8, 9), number(2, 0), number(3, f(1.0)), attribute(true, 0, 0x70), EXIT,
    ];
    let (triangles, quads) = (1 | 3 << 8, 2 | 3 << 8);
    let cases = [
        (triangles, 1.0, LEFT),
        (triangles, 7.0, LEFT),
        (triangles | 1 << 4, 4.2, LEFT),
        (quads, 1.0, [true; 4]),
        (quads | 2 << 4, 5.5, [true; 4]),
        (quads, 64.0, [true; 4]),
        // Nothing of it is drawn.
        (quads, 0.0, [false; 4]),
    ];
    for (kind, level, seen) in cases {
        m.write(CODE + EVALUATION as u64, &shader(&[], &code));
        let mut before = targets();
        before.extend([(0x830, vec![1, EVALUATION]), (0xc8, vec![kind]), (0x373, vec![3]), (0x586, vec![14])]);
        before.push((0xc9, vec![f(level); 6]));
        white_triangle(&mut m, &before);
        assert_eq!(sides(&mut m, TARGET, SIDE), seen, "kind {kind:#x}, level {level}");
    }
}

/// The control program turns each corner around and chooses the levels, and the evaluation program finds the place between
/// the corners.
#[test]
fn control_programs_make_corners() {
    let Some(mut m) = machine() else { return };
    let f = f32::to_bits;
    let of_patch = 1u64 << 31;
    let of_vertex = |code: u64, r: u64| code & !(0xff << 39) | r << 39;
    for (level, seen) in [(3.0, RIGHT), (16.0, RIGHT), (0.0, [false; 4])] {
        let mut control = vec![
            0xf0c8_0000_0007_0000 | 0x11 << 20 | 12,
            of_vertex(attribute(false, 0, 0x70), 12),
            0x5c58_0000_0007_ff00 | 1 << 45,
            attribute(true, 0, 0x70),
        ];
        control.extend((4..8).map(|r| number(r, f(level))));
        control.extend([attribute(true, 4, 0) | of_patch, attribute(true, 4, 0x10) | of_patch, EXIT]);
        m.write(CODE + GEOMETRY as u64, &shader(&[(2, 3 << 24)], &control));
        let mut code = vec![0xefd8_ff80_0007_ff00 | 0x2f0 << 20 | 4];
        // The third one is what is missing from 1.
        code.extend([number(6, f(1.0)), 0x5c58 << 48 | ALWAYS | 1 << 45 | 4 << 20 | 6 << 8 | 6]);
        code.push(0x5c58 << 48 | ALWAYS | 1 << 45 | 5 << 20 | 6 << 8 | 6);
        code.extend([number(20, 0), number(21, 1), number(22, 2)]);
        for i in 0..3 {
            code.push(of_vertex(attribute(false, 8 + i * 4, 0x70), 20 + i));
        }
        for c in 0..4 {
            code.extend([product(c, 8 + c, 4), joined(c, 12 + c, 5, c), joined(c, 16 + c, 6, c)]);
        }
        code.extend([attribute(true, 0, 0x70), EXIT]);
        m.write(CODE + EVALUATION as u64, &shader(&[], &code));
        let mut before = targets();
        before.extend([(0x820, vec![1, GEOMETRY]), (0x830, vec![1, EVALUATION]), (0xc8, vec![1 | 3 << 8])]);
        before.extend([(0x373, vec![3]), (0x586, vec![14])]);
        white_triangle(&mut m, &before);
        assert_eq!(sides(&mut m, TARGET, SIDE), seen, "level {level}");
    }
}
