// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/cores.rs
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

//! Several cores that run the same code and share memory at the same time.
#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]

use std::sync::atomic::{AtomicU32, Ordering};

use renegadecpu::jit::Jit;
use renegadecpu::mem::{Memory, Perm};
use renegadecpu::{Cpu, Stop};

const CODE: u64 = 0x71_0000_0000;
const DATA: u64 = 0x10_0000;

fn memory(windowed: bool, code: &[u32]) -> Memory {
    let mem = if windowed { Memory::new() } else { Memory::without_window() };
    mem.map(CODE, 0x1000, Perm::RX, 0).unwrap();
    let bytes: Vec<u8> = code.iter().flat_map(|w| w.to_le_bytes()).collect();
    mem.write_forced(CODE, &bytes).unwrap();
    // Code that nobody runs, for changing it.
    mem.map(CODE + 0x1000, 0x1000, Perm::RX, 0).unwrap();
    mem.map(DATA, 0x1000, Perm::RW, 0).unwrap();
    mem
}

/// Runs a core for each set of registers until all of them stop, with other things going on.
fn run(mem: &Memory, cores: &[Vec<(usize, u64)>]) {
    let first = Jit::new().unwrap();
    let left = AtomicU32::new(cores.len() as u32);
    std::thread::scope(|scope| {
        for registers in cores {
            let (mut jit, left) = (first.another(), &left);
            scope.spawn(move || {
                let mut cpu = Cpu::new(|| 0);
                cpu.pc = CODE;
                registers.iter().for_each(|&(i, v)| cpu.x[i] = v);
                loop {
                    match jit.run(&mut cpu, mem, 10_000) {
                        None => {}
                        Some(Stop::Svc(0)) => break,
                        other => panic!("{other:x?} at {:x}", cpu.pc),
                    }
                }
                left.fetch_sub(1, Ordering::SeqCst);
            });
        }
        // All compiled code goes away now and then, and writes to the data become slow ones.
        while left.load(Ordering::SeqCst) != 0 {
            mem.write_forced(CODE + 0x1000, &[1]).unwrap();
            mem.watch(DATA, 0x100);
            std::thread::sleep(std::time::Duration::from_micros(300));
        }
    });
}

#[test]
fn exclusive_stores_never_lose_anything() {
    const ROUNDS: u64 = 300_000;
    let code = [
        0x885f_fc01, // ldaxr w1, [x0]
        0x1100_0421, // add w1, w1, #1
        0x8802_fc01, // stlxr w2, w1, [x0]
        0x35ff_ffa2, // cbnz w2, ldaxr
        0xf100_0463, // subs x3, x3, #1
        0x54ff_ff61, // b.ne ldaxr
        0xd400_0001, // svc #0
    ];
    for windowed in [true, false] {
        let mem = memory(windowed, &code);
        run(&mem, &vec![vec![(0, DATA), (3, ROUNDS)]; 4]);
        assert_eq!(u32::from_le_bytes(mem.read(DATA).unwrap()) as u64, 4 * ROUNDS, "window: {windowed}");
    }
}

/// Both halves change together, with the address and the values in different registers of the host.
#[test]
fn exclusive_pairs_never_lose_anything() {
    const ROUNDS: u64 = 200_000;
    for [base, one, two, status] in [[0, 1, 2, 4], [2, 0, 1, 4], [4, 2, 0, 1], [1, 4, 2, 0]] {
        let code = [
            0xc87f_8000 | two << 10 | base << 5 | one,               // ldaxp one, two, [base]
            0x9100_0400 | one << 5 | one,                            // add one, one, #1
            0x9100_0c00 | two << 5 | two,                            // add two, two, #3
            0xc820_8000 | status << 16 | two << 10 | base << 5 | one, // stlxp status, one, two, [base]
            0x35ff_ff80 | status,                                    // cbnz status, ldaxp
            0xf100_0463,                                             // subs x3, x3, #1
            0x54ff_ff41,                                             // b.ne ldaxp
            0xd400_0001,                                             // svc #0
        ];
        for windowed in [true, false] {
            let mem = memory(windowed, &code);
            run(&mem, &vec![vec![(base as usize, DATA), (3, ROUNDS)]; 4]);
            let halves = [DATA, DATA + 8].map(|at| u64::from_le_bytes(mem.read(at).unwrap()));
            assert_eq!(halves, [4 * ROUNDS, 12 * ROUNDS], "window: {windowed}, {code:x?}");
        }
    }
}

/// Peterson's lock only works if each core sees the other's writes in time.
#[test]
fn ordered_accesses_are_in_order() {
    const ROUNDS: u64 = 300_000;
    let code = [
        0x889f_fc08, // stlr w8, [x0]: I want it
        0x889f_fca6, // stlr w6, [x5]: but you first
        0x88df_fc81, // ldar w1, [x4]
        0x3400_0081, // cbz w1, enter
        0x88df_fca1, // ldar w1, [x5]
        0x6b06_003f, // cmp w1, w6
        0x54ff_ff80, // b.eq ldar w1, [x4]
        0xb940_00e1, // enter: ldr w1, [x7]
        0x1100_0421, // add w1, w1, #1
        0xb900_00e1, // str w1, [x7]
        0x889f_fc1f, // stlr wzr, [x0]
        0xf100_0463, // subs x3, x3, #1
        0x54ff_fe81, // b.ne start
        0xd400_0001, // svc #0
    ];
    let mem = memory(true, &code);
    let (flags, turn, count) = ([DATA + 0x200, DATA + 0x280], DATA + 0x300, DATA + 0x380);
    let core = |me: usize| {
        vec![(0, flags[me]), (4, flags[1 - me]), (5, turn), (6, 1 - me as u64), (7, count), (8, 1), (3, ROUNDS)]
    };
    run(&mem, &[core(0), core(1)]);
    assert_eq!(u32::from_le_bytes(mem.read(count).unwrap()) as u64, 2 * ROUNDS);
}
