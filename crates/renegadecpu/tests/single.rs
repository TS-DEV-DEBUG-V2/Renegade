// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/single.rs
//   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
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

//! Runs single vector instructions compiled and interpreted, so that a mistake names the instruction.
#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]

use renegadecpu::decode::decode;
use renegadecpu::jit::Jit;
use renegadecpu::mem::{Memory, Perm};
use renegadecpu::{interp, Cpu, Stop};

const CODE: u64 = 0x71_0000_0000;
const DATA: u64 = 0x10_0000;
const SVC: u32 = 0xd400_0001;
/// Instructions in one program. Each has its own registers, so none reads what another wrote.
const EACH: usize = 200;

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let z = (*state ^ *state >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ z >> 31
}

/// Lanes that are often at the ends of their range.
fn value(state: &mut u64) -> u128 {
    let mut half = || {
        let (r, edges) = (next(state), next(state));
        let ends = [0u8, 0xff, 0x80, 0x7f, 1, 0xfe, 0, 0xff];
        let special = u64::from_le_bytes(std::array::from_fn(|i| ends[(edges >> (i * 3)) as usize % 8]));
        if edges >> 60 < 8 { special } else { r }
    };
    (half() as u128) << 64 | half() as u128
}

/// Numbers of a usual size with few digits, so that halves and whole numbers are common, and sometimes anything.
fn real(state: &mut u64) -> u128 {
    let r = next(state);
    let number = |r: u64| (r as i32 >> (r >> 32 & 31)) as f64 / [1.0, 2.0, 4.0, 65536.0][(r >> 40 & 3) as usize];
    match r >> 60 {
        0..6 => (0..4).fold(0, |all, _| all << 32 | (number(next(state)) as f32).to_bits() as u128),
        6..12 => (number(next(state)).to_bits() as u128) << 64 | number(next(state)).to_bits() as u128,
        12 => (0..4).fold(0, |all, i| all << 32 | [0x3eff_ffffu128, 0xbeff_ffff, 0x8000_0000, 0x4b00_0001][i]),
        _ => value(state),
    }
}

fn compare(groups: &[(u32, u32)], window: bool) {
    compare_with(groups, window, value);
}

fn compare_with(groups: &[(u32, u32)], window: bool, value: fn(&mut u64) -> u128) {
    let mut state = 1;
    let mut wrong = std::collections::BTreeMap::new();
    let mut ran = 0;
    let memory = |window| {
        let mem = if window { Memory::new() } else { Memory::without_window() };
        mem.map(CODE, 0x1000, Perm::RX, 0).unwrap();
        mem.map(DATA, 0x2000, Perm::RW, 0).unwrap();
        mem
    };
    let (mut mem_a, mut mem_b) = (memory(true), memory(window));
    let mut jit = Jit::new().unwrap();
    for &(mask, fixed) in groups {
        for _ in 0..EACH {
            let word = next(&mut state) as u32 & !mask | fixed;
            let bytes: Vec<u8> = (0..0x2000).map(|_| next(&mut state) as u8).collect();
            let mut a = Cpu::new(|| 0);
            for i in 0..32 {
                a.v[i] = value(&mut state);
                // Mostly inside one page, sometimes across two, sometimes past the end.
                a.x[i] = DATA + next(&mut state) % 0x2010;
            }
            let mut b = a.clone();
            for mem in [&mut mem_a, &mut mem_b] {
                mem.write_bytes(DATA, &bytes).unwrap();
                mem.write_forced(CODE, &[word, SVC].map(u32::to_le_bytes).concat()).unwrap();
            }
            (a.pc, b.pc) = (CODE, CODE);
            let first = interp::run(&mut a, &mut mem_a, 2);
            let second = jit.run(&mut b, &mut mem_b, 2);
            ran += (first == Some(Stop::Svc(0))) as u32;
            let (mut left, mut right) = (vec![0; 0x2000], vec![0; 0x2000]);
            mem_a.read_bytes(DATA, &mut left).unwrap();
            mem_b.read_bytes(DATA, &mut right).unwrap();
            if first != second || a.v != b.v || a.x != b.x || a.fpsr != b.fpsr || left != right {
                let changed = (0..32).find(|&i| a.v[i] != b.v[i]);
                let detail = changed.map(|i| format!("v{i}: {:032x} is {:032x}", a.v[i], b.v[i]));
                let detail = detail.unwrap_or(format!("{first:?} is {second:?}, saturation {:x} is {:x}", a.fpsr, b.fpsr));
                // One line for each operation and size.
                wrong.entry(word & 0xffe0_fc00).or_insert(format!("{word:08x} {:?} {detail}", decode(word)));
            }
        }
    }
    let list: Vec<_> = wrong.values().take(40).cloned().collect();
    assert!(wrong.is_empty(), "{} kinds are wrong:\n{}", wrong.len(), list.join("\n"));
    assert!(ran as usize > groups.len() * EACH / 4, "only {ran} instructions exist");
}

#[test]
fn lanes() {
    let mut groups = Vec::new();
    for op in 0..16 {
        groups.push((0x9f20_fc00, 0x0e20_0000 | op << 12));
        groups.push((0x9f00_f400, 0x0f00_0000 | op << 12));
    }
    for op in 0..32 {
        groups.push((0x9f20_fc00, 0x0e20_0400 | op << 11));
        groups.push((0x9f80_fc00, 0x0f00_0400 | op << 11));
        groups.push((0x9f3f_fc00, 0x0e20_0800 | op << 12));
    }
    for op in 0..8 {
        groups.push((0xbf20_fc00, 0x0e00_0800 | op << 12));
    }
    groups.extend([(0xbfe0_8400, 0x2e00_0000), (0xbfe0_fc00, 0x0e00_0000)]);
    compare(&groups, true);
}

#[test]
fn conversions() {
    let mut groups = vec![(0xffe0_fc00, 0x5e00_0400)];
    for bits in [0x5f00_e400, 0x7f00_e400, 0x5f00_fc00, 0x7f00_fc00, 0x0f00_e400, 0x4f00_e400, 0x2f00_e400, 0x6f00_e400] {
        // The first bits of the immediate choose the size.
        groups.extend([(0xffe0_fc00, bits | 0x20_0000), (0xffc0_fc00, bits | 0x40_0000)]);
    }
    for double in [0, 0x40_0000] {
        for op in [0x7e21_d800, 0x5e21_d800, 0x1e26_4000, 0x1e24_4000, 0x1e24_c000, 0x1e25_4000, 0x1e25_c000] {
            groups.push((0xffff_fc00, op | double));
        }
        for wide in [0, 0x8000_0000] {
            for op in [0x1e24_0000, 0x1e25_0000, 0x1e20_0000, 0x1e21_0000, 0x1e38_0000, 0x1e39_0000] {
                groups.push((0xffff_fc00, op | double | wide));
            }
            for op in [0x1e18_8000, 0x1e19_8000, 0x1e02_8000, 0x1e03_8000] {
                groups.push((0xffff_8000, op | double | wide));
            }
        }
        for op in [0x18, 0x19, 0x1d, 0x1b, 0x16, 0x17, 0x0f] {
            groups.push((0x9f7f_fc00, 0x0e21_0800 & !(((op == 0x0f) as u32) << 16) | op << 12 | double));
            groups.push((0x9fff_fc00, 0x0ea1_0800 & !(((op == 0x0f) as u32) << 16) | op << 12 | double));
        }
    }
    compare_with(&groups, true, real);
}

const MEMORY: [(u32, u32); 17] = [
    (0xbfff_f000, 0x0c00_0000),
    (0xbfbf_f000, 0x0c9f_4000),
    (0xbfa0_f000, 0x0c80_0000),
    (0xbfa0_f000, 0x0c80_4000),
    (0xbfa0_f000, 0x0c80_8000),
    (0xbf80_0000, 0x0d80_0000),
    (0xbfff_f000, 0x0c00_7000),
    (0xbfff_f000, 0x0c40_7000),
    (0xbfa0_f000, 0x0c80_7000),
    (0xbfa0_f000, 0x0c80_a000),
    (0xbfa0_f000, 0x0c80_6000),
    (0xbfa0_f000, 0x0c80_2000),
    (0xbfbf_0000, 0x0d00_0000),
    (0xbfa0_0000, 0x0d80_0000),
    (0xbfff_f000, 0x0d40_c000),
    (0xbfe0_f000, 0x0dc0_c000),
    (0xffff_ffe0, 0xd50b_7420),
];

#[test]
fn memory_through_the_window() {
    compare(&MEMORY, true);
}

#[test]
fn memory_through_page_tables() {
    compare(&MEMORY, false);
}

#[test]
fn sums_and_comparisons_with_zero() {
    let mut groups = vec![(0xbfe0_fc00, 0x0e20_bc00), (0xffff_fc00, 0x4eb1_b800), (0xffa0_fc00, 0x7ea0_d400), (0xbf80_fc00, 0x0f00_fc00)];
    for op in [0x0ea0_c800, 0x2ea0_c800, 0x0ea0_d800, 0x2ea0_d800, 0x0ea0_e800] {
        groups.push((0xbfbf_fc00, op));
    }
    compare_with(&groups, true, real);
    compare(&groups, true);
}
