// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/estimates.rs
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

//! The rough values of 1/√x and 1/x, for every entry of the tables that ARM64 defines them with.
#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]

use renegadecpu::interp;
use renegadecpu::jit::Jit;
use renegadecpu::mem::{Memory, Perm};
use renegadecpu::Cpu;

const CODE: u64 = 0x71_0000_0000;

#[test]
fn compiled_estimates_are_those_of_the_tables() {
    // frsqrte v1.4s, v0.4s; frecpe v2.4s, v0.4s; frsqrte s3, s0; frecpe s4, s0; frsqrte v5.2s, v0.2s; svc #0
    let words = [0x6ea1_d801u32, 0x4ea1_d802, 0x7ea1_d803, 0x5ea1_d804, 0x2ea1_d805, 0xd400_0001];
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let mem = Memory::new();
    mem.map(CODE, 0x1000, Perm::RX, 0).unwrap();
    mem.write_forced(CODE, &code).unwrap();
    let mut jit = Jit::new().unwrap();
    for part in 0..1u32 << 11 {
        // All exponents, both halves of each part, and their ends.
        let lane = |i: u32| (part << 14 | [0, 0x3fff, 0x2000, 1][i as usize]).wrapping_add((part % 251) << 25);
        let v = (0..4).fold(0u128, |all, i| all | (lane(i) as u128) << (i * 32));
        let results = [true, false].map(|is_compiled| {
            let mut cpu = Cpu::new(|| 0);
            (cpu.pc, cpu.v[0]) = (CODE, v);
            if is_compiled {
                jit.run(&mut cpu, &mem, 100);
            } else {
                interp::run(&mut cpu, &mem, 100);
            }
            cpu.v
        });
        assert_eq!(results[0], results[1], "{v:x}");
    }
}
