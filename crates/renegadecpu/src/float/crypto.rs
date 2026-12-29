// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/float/crypto.rs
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

//! AES, SHA-1 and SHA-256.

use super::{bits, reg};
use crate::Cpu;

const fn double(v: u8) -> u8 {
    v << 1 ^ if v & 0x80 != 0 { 0x1b } else { 0 }
}

/// The product in the field that AES works in.
const fn product(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0;
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        a = double(a);
        b >>= 1;
    }
    r
}

/// Substitutes of all bytes, and the way back.
const BOXES: ([u8; 256], [u8; 256]) = {
    let (mut there, mut back) = ([0; 256], [0; 256]);
    // `p` goes through all numbers but 0, and `q` is always its inverse.
    let (mut p, mut q) = (1u8, 1u8);
    loop {
        p = product(p, 3);
        q = product(q, 0xf6);
        there[p as usize] =
            q ^ q.rotate_left(1) ^ q.rotate_left(2) ^ q.rotate_left(3) ^ q.rotate_left(4) ^ 0x63;
        if p == 1 {
            break;
        }
    }
    there[0] = 0x63;
    let mut i = 0;
    while i < 256 {
        back[there[i] as usize] = i as u8;
        i += 1;
    }
    (there, back)
};
static SUBSTITUTES: [u8; 256] = BOXES.0;
static ORIGINALS: [u8; 256] = BOXES.1;

fn mix(state: u128, factors: [u8; 4]) -> u128 {
    let b = state.to_le_bytes();
    let mixed = |i: usize| (0..4).fold(0, |r, k| r ^ product(b[i / 4 * 4 + (i + k) % 4], factors[k]));
    u128::from_le_bytes(std::array::from_fn(mixed))
}

pub fn aes(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (d, n) = (cpu.v[reg(w, 0)], cpu.v[reg(w, 5)]);
    let state = (d ^ n).to_le_bytes();
    cpu.v[reg(w, 0)] = match bits(w, 12, 5) {
        // Row `i % 4` moves by as many columns.
        4 => u128::from_le_bytes(std::array::from_fn(|i| SUBSTITUTES[state[(i + i % 4 * 4) % 16] as usize])),
        5 => u128::from_le_bytes(std::array::from_fn(|i| ORIGINALS[state[(i + 16 - i % 4 * 4) % 16] as usize])),
        6 => mix(n, [2, 3, 1, 1]),
        7 => mix(n, [14, 11, 13, 9]),
        _ => return None,
    };
    Some(())
}

fn words(v: u128) -> [u32; 4] {
    std::array::from_fn(|i| (v >> (i * 32)) as u32)
}

fn join(w: [u32; 4]) -> u128 {
    w.iter().rev().fold(0, |v, &w| v << 32 | w as u128)
}

fn choose(a: u32, b: u32, c: u32) -> u32 {
    a & b | !a & c
}

fn majority(a: u32, b: u32, c: u32) -> u32 {
    a & b | a & c | b & c
}

/// Four rounds of SHA-256.
fn rounds_256(x: u128, y: u128, w: [u32; 4]) -> (u128, u128) {
    let ([mut a, mut b, mut c, mut d], [mut e, mut f, mut g, mut h]) = (words(x), words(y));
    for w in w {
        let sum = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let one = h.wrapping_add(sum).wrapping_add(choose(e, f, g)).wrapping_add(w);
        let sum = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let two = sum.wrapping_add(majority(a, b, c));
        (h, g, f, e) = (g, f, e, d.wrapping_add(one));
        (d, c, b, a) = (c, b, a, one.wrapping_add(two));
    }
    (join([a, b, c, d]), join([e, f, g, h]))
}

/// Four rounds of SHA-1.
fn rounds_1(x: u128, mut e: u32, w: [u32; 4], f: fn(u32, u32, u32) -> u32) -> u128 {
    let [mut a, mut b, mut c, mut d] = words(x);
    for w in w {
        let next = e.wrapping_add(a.rotate_left(5)).wrapping_add(f(b, c, d)).wrapping_add(w);
        (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
    }
    join([a, b, c, d])
}

pub fn sha_three(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (d, n, m) = (cpu.v[reg(w, 0)], cpu.v[reg(w, 5)], cpu.v[reg(w, 16)]);
    cpu.v[reg(w, 0)] = match bits(w, 12, 3) {
        0 => rounds_1(d, n as u32, words(m), choose),
        1 => rounds_1(d, n as u32, words(m), |a, b, c| a ^ b ^ c),
        2 => rounds_1(d, n as u32, words(m), majority),
        3 => (d >> 64 | n << 64) ^ d ^ m,
        4 => rounds_256(d, n, words(m)).0,
        5 => rounds_256(n, d, words(m)).1,
        6 => {
            let (d, n, m) = (words(d), words(n), words(m));
            let small = |v: u32| v.rotate_right(17) ^ v.rotate_right(19) ^ v >> 10;
            let add = |a: u32, b: u32, c: u32| a.wrapping_add(b).wrapping_add(c);
            let (r0, r1) = (add(small(m[2]), d[0], n[1]), add(small(m[3]), d[1], n[2]));
            join([r0, r1, add(small(r0), d[2], n[3]), add(small(r1), d[3], m[0])])
        }
        _ => return None,
    };
    Some(())
}

pub fn sha_two(cpu: &mut Cpu, w: u32) -> Option<()> {
    let (d, n) = (cpu.v[reg(w, 0)], cpu.v[reg(w, 5)]);
    cpu.v[reg(w, 0)] = match bits(w, 12, 5) {
        0 => (n as u32).rotate_left(30) as u128,
        1 => {
            let t = words(d ^ n >> 32);
            let mut r = t.map(|v| v.rotate_left(1));
            r[3] ^= t[0].rotate_left(2);
            join(r)
        }
        2 => {
            let (t, d) = (words(d >> 32 | n << 96), words(d));
            join(std::array::from_fn(|i| {
                let small = t[i].rotate_right(7) ^ t[i].rotate_right(18) ^ t[i] >> 3;
                small.wrapping_add(d[i])
            }))
        }
        _ => return None,
    };
    Some(())
}
