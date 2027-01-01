// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/small.rs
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


//! Runs 32-bit ARM programs on every engine. The .bin files come from `tools/assemble32.sh`.
#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]

use renegadecpu::arm32;
use renegadecpu::interp;
use renegadecpu::jit::Jit;
use renegadecpu::mem::{Memory, Perm};
use renegadecpu::{Cpu, Stop};

const CODE: u64 = 0x20_0000;
const DATA: u64 = 0x40_0000;
const STACK: u64 = 0x60_0000;
const SIZE: u64 = 0x1_0000;
/// Nothing is there, so that the return of a program is noticed.
const END: u32 = 0xffff_0000;
const WORDS: u32 = 400;

/// The same programs, made for the host.
#[allow(unused_unsafe, clippy::all)]
mod native {
    macro_rules! function {
        ($($name:ident($($v:ident),*) -> $out:ty: $what:expr;)*) => {$(
            #[inline(always)]
            fn $name<T: Number>($($v: T),*) -> $out { $what }
        )*};
    }

    /// What `small.rs` has as functions.
    pub trait Number: Copy {
        fn all(self, other: Self, what: u32) -> Self;
        fn zeros(self) -> u32;
    }
    macro_rules! numbers {
        ($($t:ty)*) => {$(impl Number for $t {
            #[inline(always)]
            fn all(self, other: $t, what: u32) -> $t {
                match what {
                    0 => self.wrapping_div(other),
                    1 => self.wrapping_rem(other),
                    2 => self.saturating_add(other),
                    3 => self.saturating_sub(other),
                    _ => self.swap_bytes(),
                }
            }
            #[inline(always)]
            fn zeros(self) -> u32 { self.leading_zeros() }
        })*};
    }
    numbers!(u8 i8 u16 i16 u32 i32);
    function! {
        unchecked_div(x, y) -> T: x.all(y, 0);
        unchecked_rem(x, y) -> T: x.all(y, 1);
        saturating_add(x, y) -> T: x.all(y, 2);
        saturating_sub(x, y) -> T: x.all(y, 3);
        bswap(x) -> T: x.all(x, 4);
        ctlz(x) -> u32: x.zeros();
    }
    #[inline(always)]
    fn rotate_left(x: u32, by: u32) -> u32 {
        x.rotate_left(by)
    }
    #[inline(always)]
    fn sqrtf32(x: f32) -> f32 {
        x.sqrt()
    }
    #[inline(always)]
    fn sqrtf64(x: f64) -> f64 {
        x.sqrt()
    }

    include!("guest32/programs.rs");
}

fn random_words(seed: u32) -> Vec<u32> {
    let mut state = seed as u64 + 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    };
    (0..WORDS)
        .map(|_| match next() % 8 {
            0 => next() >> (next() % 32),
            1 => (next() as i32 >> (next() % 32)) as u32,
            2 => [0, 1, u32::MAX, 0x8000_0000, 0x7fff_ffff, 0xffff, 0x8000, 0xff][next() as usize % 8],
            _ => next(),
        })
        .collect()
}

/// A guest that is about to call the code with these arguments.
fn machine(code: &[u8], is_thumb: bool, arguments: [u32; 3], words: &[u32]) -> (Cpu, Memory) {
    let mem = Memory::new();
    mem.map(CODE, (code.len() as u64).next_multiple_of(0x1000), Perm::RX, 0).unwrap();
    mem.write_forced(CODE, code).unwrap();
    for at in [DATA, STACK] {
        mem.map(at, SIZE, Perm::RW, 0).unwrap();
    }
    for (i, word) in words.iter().enumerate() {
        mem.write(DATA + i as u64 * 4, word.to_le_bytes()).unwrap();
    }
    let mut cpu = Cpu::new(|| 0x1_2345_6789);
    cpu.is_32 = true;
    cpu.pc = arm32::place(CODE as u32 | is_thumb as u32);
    for (x, v) in cpu.x.iter_mut().zip(arguments) {
        *x = v as u64;
    }
    cpu.x[13] = STACK + SIZE;
    cpu.x[14] = END as u64;
    (cpu, mem)
}

fn words_of(mem: &Memory) -> Vec<u32> {
    (0..WORDS as u64).map(|i| u32::from_le_bytes(mem.read(DATA + i * 4).unwrap())).collect()
}

fn finished(cpu: &Cpu, stop: Option<Stop>, what: &str) {
    assert!(matches!(stop, Some(Stop::Fault(_))) && cpu.guest_pc() == END as u64, "{what}: {stop:x?} at {:x}", cpu.guest_pc());
}

fn same_as_native(code: &[u8], is_thumb: bool) {
    const LIMIT: u64 = 100_000_000;
    for which in 0..6 {
        let mut jit = Jit::new().unwrap();
        for seed in 0..12 {
            let words = random_words(seed * 7 + which);
            let mut expected = words.clone();
            // SAFETY: the programs stay in the memory that they are given.
            let answer = unsafe { native::program(which, expected.as_mut_ptr() as usize, WORDS) };
            let what = format!("program {which}, seed {seed}, Thumb {is_thumb}");

            let (mut cpu, mem) = machine(code, is_thumb, [which, DATA as u32, WORDS], &words);
            let stop = interp::run(&mut cpu, &mem, LIMIT);
            finished(&cpu, stop, &format!("{what}, interpreter"));
            assert_eq!(cpu.x[0] as u32, answer, "{what}, interpreter");
            assert!(words_of(&mem) == expected, "{what}, interpreter: memory");

            let (mut cpu, mem) = machine(code, is_thumb, [which, DATA as u32, WORDS], &words);
            let stop = jit.run(&mut cpu, &mem, LIMIT);
            finished(&cpu, stop, &format!("{what}, JIT"));
            assert_eq!(cpu.x[0] as u32, answer, "{what}, JIT");
            assert!(words_of(&mem) == expected, "{what}, JIT: memory");
        }
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the host would stop at sums that wrap")]
fn arm_programs_get_the_answers_of_the_host() {
    same_as_native(include_bytes!("guest32/programs_arm.bin"), false);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "the host would stop at sums that wrap")]
fn thumb_programs_get_the_answers_of_the_host() {
    same_as_native(include_bytes!("guest32/programs_thumb.bin"), true);
}

#[test]
fn a_program_that_checks_itself() {
    let code = include_bytes!("guest32/mixed.bin");
    for with_jit in [false, true] {
        // In small pieces too, so that it stops in the middle of what one instruction became.
        for limit in [100_000, 7, 1] {
            let (mut cpu, mem) = machine(code, false, [0, DATA as u32, 0], &[]);
            cpu.tpidrro = 0x1234_5000;
            let mut jit = Jit::new().unwrap();
            let mut left = 100_000u64;
            let stop = loop {
                let stop = if with_jit { jit.run(&mut cpu, &mem, limit) } else { interp::run(&mut cpu, &mem, limit) };
                left = left.saturating_sub(limit);
                if stop.is_some() || left == 0 {
                    break stop;
                }
            };
            finished(&cpu, stop, &format!("JIT {with_jit}, {limit} at once"));
            assert_eq!(cpu.x[0], 0, "JIT {with_jit}, {limit} at once: check failed");
            assert_eq!(cpu.x[13], STACK + SIZE);
        }
    }
}

/// `ldr r0, [r1], r0`: the base moves by what the register had before it was loaded.
#[test]
fn a_loaded_offset_counts_as_it_was() {
    let code: Vec<u8> = [0xe691_0000u32, 0xe12f_ff1e].iter().flat_map(|w| w.to_le_bytes()).collect();
    for jit in [false, true] {
        let (mut cpu, mem) = machine(&code, false, [8, DATA as u32, 0], &[0x1234_5678]);
        let stop = if jit { Jit::new().unwrap().run(&mut cpu, &mem, 1000) } else { interp::run(&mut cpu, &mem, 1000) };
        finished(&cpu, stop, "one load");
        assert_eq!((cpu.x[0], cpu.x[1]), (0x1234_5678, DATA + 8), "JIT {jit}");
    }
}
