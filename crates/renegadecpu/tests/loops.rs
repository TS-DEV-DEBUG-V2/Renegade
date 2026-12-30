// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/loops.rs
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

//! Loops of one block, which keep their registers in the host's, compiled and interpreted.
#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]

use renegadecpu::decode::{decode, Inst};
use renegadecpu::jit::Jit;
use renegadecpu::mem::{Memory, Perm};
use renegadecpu::{interp, Cpu, Stop};

const CODE: u64 = 0x71_0000_0000;
const DATA: u64 = 0x10_0000;
const SIZE: usize = 0x4000;
const SVC: u32 = 0xd400_0001;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    fn below(&mut self, n: u32) -> u32 {
        (self.next() % n as u64) as u32
    }

    /// An instruction for the inside of a loop. Registers are few, so that rounds depend on each other.
    fn word(&mut self, registers: u32) -> u32 {
        loop {
            let (rd, rn, rm) = (self.below(registers), self.below(registers), self.below(registers));
            let regs = rm << 16 | rn << 5 | rd;
            let wide = self.below(2) << 31;
            let small = self.below(64) << 10;
            let cond = self.below(16) << 12;
            let word = match self.below(16) {
                0 => 0x1100_0000 | wide | small | rn << 5 | rd,
                1 => 0x5100_0000 | wide | small | rn << 5 | rd,
                2 => 0x3100_0000 | wide | small | rn << 5 | rd,
                3 => 0x7100_0000 | wide | small | rn << 5 | if self.below(2) == 0 { 31 } else { rd },
                4 => 0x0b00_0000 | wide | self.below(2) << 30 | self.below(2) << 29 | regs,
                5 => 0x0a00_0000 | wide | self.below(4) << 29 | regs,
                6 => 0x1a80_0000 | wide | self.below(2) << 30 | self.below(2) << 10 | cond | regs,
                7 => 0x7a40_0000 | wide | self.below(2) << 30 | cond | rm << 16 | rn << 5 | self.below(16),
                8 => 0x1a00_0000 | wide | self.below(4) << 29 | regs,
                // Memory at X20, X21 with writeback and with small offsets.
                9 => 0xb840_0400 | self.below(4) << 12 | 20 << 5 | rd,
                10 => 0xb800_0400 | self.below(4) << 12 | 21 << 5 | rd,
                11 => 0x3940_0000 | self.below(64) << 10 | 20 << 5 | rd,
                // Forward out of the loop, or over a part of it.
                12 => 0x5400_0000 | (1 + self.below(6)) << 5 | self.below(16),
                13 => 0x3400_0000 | wide | self.below(2) << 24 | (1 + self.below(6)) << 5 | rd,
                14 => 0x5300_0000 | self.below(2) << 30 | [7, 15][self.below(2) as usize] << 10 | rn << 5 | rd,
                _ => 0xaa00_03e0 | rm << 16 | rd,
            };
            if !matches!(decode(word), Inst::Undefined(_)) {
                return word;
            }
        }
    }

    /// A branch over `back` instructions to the start.
    fn end(&mut self, back: u32) -> u32 {
        let offset = back.wrapping_neg();
        let rt = self.below(4);
        match self.below(8) {
            0..=3 => 0x5400_0000 | (offset & 0x7_ffff) << 5 | self.below(16),
            4 | 5 => 0x3400_0000 | self.below(2) << 31 | self.below(2) << 24 | (offset & 0x7_ffff) << 5 | rt,
            6 => 0x3600_0000 | self.below(2) << 24 | self.below(32) << 19 | (offset & 0x3fff) << 5 | rt,
            _ => 0x1400_0000 | offset & 0x3ff_ffff,
        }
    }
}

fn compare(window: bool) {
    let mut random = Random(7 + window as u64);
    let mut jit = Jit::new().unwrap();
    let mut memories = [Memory::without_window(), if window { Memory::new() } else { Memory::without_window() }];
    for mem in &mut memories {
        mem.map(CODE, 0x1000, Perm::RX, 0).unwrap();
        mem.map(DATA, SIZE as u64, Perm::RW, 0).unwrap();
    }
    let [mut mem_a, mut mem_b] = memories;
    let (mut finished, mut paused) = (0, 0);
    for round in 0..8_000 {
        // Sometimes more registers than the host has.
        let registers = if round % 5 == 0 { 16 } else { 3 + random.below(5) };
        let length = 1 + random.below(12);
        let mut words: Vec<u32> = (0..length).map(|_| random.word(registers)).collect();
        words.push(random.end(length));
        words.extend([SVC; 8]);
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        for mem in [&mut mem_a, &mut mem_b] {
            mem.write_forced(CODE, &code).unwrap();
        }
        let mut a = Cpu::new(|| 0);
        a.pc = CODE;
        for i in 0..32 {
            a.x[i] = match random.below(3) {
                0 => random.below(40) as u64,
                1 => (random.below(40) as u64).wrapping_neg(),
                _ => random.next(),
            };
        }
        a.x[20] = DATA + 0x1000 + random.below(0x800) as u64;
        a.x[21] = DATA + 0x2000 + random.below(0x800) as u64;
        a.flags = renegadecpu::Flags::from_nzcv(random.below(16));
        let data: Vec<u8> = (0..SIZE).map(|_| random.next() as u8).collect();
        mem_a.write_bytes(DATA, &data).unwrap();
        mem_b.write_bytes(DATA, &data).unwrap();
        let mut b = a.clone();
        let context = || words.iter().map(|w| format!("{w:08x} {:?}\n", decode(*w))).collect::<String>();

        // Goes on after a pause, which has to leave everything the next slice needs.
        for _ in 0..4 {
            let limit = 1 + random.next() % 300;
            let stop_a = interp::run(&mut a, &mut mem_a, limit);
            let stop_b = jit.run(&mut b, &mut mem_b, limit);
            assert_eq!(stop_a, stop_b, "round {round}\n{}", context());
            assert_eq!((a.pc, a.x), (b.pc, b.x), "round {round}\n{}", context());
            match stop_a {
                Some(Stop::Svc(_)) => {
                    assert_eq!(a.flags, b.flags, "round {round}\n{}", context());
                    finished += 1;
                }
                None => {
                    paused += 1;
                    continue;
                }
                _ => {}
            }
            break;
        }
        let (mut out_a, mut out_b) = (data.clone(), data);
        mem_a.read_bytes(DATA, &mut out_a).unwrap();
        mem_b.read_bytes(DATA, &mut out_b).unwrap();
        assert!(out_a == out_b, "memory differs, round {round}\n{}", context());
    }
    assert!(finished > 1000 && paused > 1000, "the mix is off: {finished} finished, {paused} paused");
}

#[test]
fn loops_through_the_window() {
    compare(true);
}

#[test]
fn loops_through_page_tables() {
    compare(false);
}
