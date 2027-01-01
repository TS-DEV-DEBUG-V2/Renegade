// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/small_calls.rs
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


//! How programs with 32-bit registers make supervisor calls.
//!
//! The calls are the same, but numbers of 64 bits take two registers, and arguments move to where there is room for the
//! halves. So they are put where the others have them first, and results are taken apart afterwards.

use renegadecpu::Cpu;

/// What each of the first eight registers would have in a program with 64 bits. `r` are those that there are.
pub(crate) fn arguments(number: u16, r: [u32; 8]) -> [u64; 8] {
    let one = |i: usize| r[i] as u64;
    let two = |low: usize, high: usize| one(low) | one(high) << 32;
    let plain: [u64; 8] = std::array::from_fn(one);
    let with = |changes: &[(usize, u64)]| {
        let mut x = plain;
        changes.iter().for_each(|&(i, v)| x[i] = v);
        x
    };
    match number {
        // Threads get their priority first and their core last.
        0x08 => with(&[(4, one(0)), (5, one(4))]),
        0x0b => with(&[(0, two(0, 1))]),
        0x0f => with(&[(2, two(2, 3))]),
        0x18 => with(&[(3, two(0, 3))]),
        0x1c | 0x34 => with(&[(3, two(3, 4))]),
        0x29 | 0x6f => with(&[(3, two(0, 3))]),
        // The operation, then both numbers, and then their upper halves.
        0x4c => with(&[(2, two(2, 4)), (3, two(3, 5)), (4, one(6))]),
        0x73 => with(&[(1, two(2, 3)), (2, two(1, 4)), (3, one(5))]),
        _ => plain,
    }
}

/// Takes the results apart that have 64 bits.
pub(crate) fn split_results(number: u16, cpu: &mut Cpu) {
    let at = match number {
        0x1e => 0,
        0x24 | 0x25 | 0x29 | 0x30 | 0x31 | 0x37 | 0x6f => 1,
        // The cores that a thread may use.
        0x0e => 2,
        _ => {
            for x in &mut cpu.x[..8] {
                *x &= u32::MAX as u64;
            }
            return;
        }
    };
    let v = cpu.x[at];
    (cpu.x[at], cpu.x[at + 1]) = (v & u32::MAX as u64, v >> 32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_come_together() {
        let r = [10, 11, 12, 13, 14, 15, 16, 17];
        // A wait for objects has its time in the first and the fourth register.
        assert_eq!(arguments(0x18, r)[1..4], [11, 12, 10 | 13 << 32]);
        // A new thread: where it starts, its argument, its stack, its priority and its core.
        assert_eq!(arguments(0x08, r)[1..6], [11, 12, 13, 10, 14]);
        assert_eq!(arguments(0x1c, r)[..4], [10, 11, 12, 13 | 14 << 32]);
    }

    #[test]
    fn results_are_taken_apart() {
        let mut cpu = Cpu::new(|| 0);
        cpu.x[1] = 0x1_0000_0002;
        split_results(0x29, &mut cpu);
        assert_eq!(cpu.x[..3], [0, 2, 1]);
    }
}
