// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/guest.rs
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

//! Runs ARM64 code on every engine. The .bin files come from `tools/assemble.sh`.
#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]

use renegadecpu::decode::{decode, Addr, Inst};
use renegadecpu::interp;
use renegadecpu::jit::Jit;
use renegadecpu::mem::{Memory, Perm};
use renegadecpu::{Cpu, Stop};

const CODE: u64 = 0x71_0000_0000;
const DATA: u64 = 0x10_0000;
const DATA_SIZE: u64 = 0x4000;

fn machine(code: &[u8]) -> (Cpu, Memory) {
    machine_with(Memory::new(), code)
}

fn machine_with(mem: Memory, code: &[u8]) -> (Cpu, Memory) {
    mem.map(CODE, (code.len() as u64).next_multiple_of(0x1000), Perm::RX, 0).unwrap();
    mem.write_forced(CODE, code).unwrap();
    mem.map(DATA, DATA_SIZE, Perm::RW, 0).unwrap();
    let mut cpu = Cpu::new(|| 0);
    cpu.pc = CODE;
    cpu.x[28] = DATA;
    (cpu, mem)
}

#[test]
fn known_answers() {
    finds_nothing_wrong(include_bytes!("guest/integer.bin"));
}

#[test]
fn hashes_and_ciphers() {
    finds_nothing_wrong(include_bytes!("guest/crypto.bin"));
}

/// Runs a program that checks itself.
fn finds_nothing_wrong(code: &[u8]) {
    let (mut cpu, mem) = machine(code);
    assert_eq!(interp::run(&mut cpu, &mem, 1_000_000), Some(Stop::Svc(0)));
    assert_eq!(cpu.x[0], 0, "interpreter: failed check (x3 = {:x})", cpu.x[3]);
    let (mut cpu, mem) = machine(code);
    assert_eq!(Jit::new().unwrap().run(&mut cpu, &mem, 1_000_000), Some(Stop::Svc(0)));
    assert_eq!(cpu.x[0], 0, "jit: failed check (x3 = {:x})", cpu.x[3]);
}

#[test]
fn rewritten_code_is_recompiled() {
    let program = |n: u32| [0xd280_0000 | n << 5, 0xd400_0001].map(u32::to_le_bytes).concat();
    let (mut cpu, mem) = machine(&program(1));
    let mut jit = Jit::new().unwrap();
    for n in 1..4 {
        mem.write_forced(CODE, &program(n)).unwrap();
        cpu.pc = CODE;
        assert_eq!(jit.run(&mut cpu, &mem, 100), Some(Stop::Svc(0)));
        assert_eq!(cpu.x[0], n as u64);
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Mostly values near the edges, where flags and shifts go wrong.
    fn value(&mut self) -> u64 {
        let r = self.next();
        match r % 6 {
            0 => 0,
            1 => u64::MAX,
            2 => 1 << (r >> 32 & 63),
            3 => (1u64 << (r >> 32 & 63)).wrapping_sub(1),
            4 => r as i32 as u64,
            _ => r,
        }
    }

    fn word(&mut self) -> u32 {
        loop {
            // Pick the group first, as most random words are not integer code.
            let group = [0x10, 0x11, 0x12, 0x13, 0x0a, 0x0b, 0x1a, 0x1b, 0x38, 0x39, 0x28, 0x29, 0x3c, 0x3d, 0x2c, 0x2d, 0x08];
            let r = self.next();
            let mut w = r as u32 & !(0x3f << 24) | group[(r >> 32) as usize % group.len()] << 24;
            if (r >> 40) % 8 == 0 {
                // A short branch: b.cond, cbz, tbz, b, bl or a return.
                let offset = 1 + (r >> 44) as u32 % 6;
                w = match (r >> 50) % 32 {
                    0 | 1 => 0x1400_0000 | offset,
                    2..=5 => 0x9400_0000 | offset,
                    6..=8 => 0xd65f_03c0,
                    n if n % 3 == 0 => 0x5400_0000 | offset << 5 | r as u32 & 15,
                    n if n % 3 == 1 => r as u32 & 0x8100_001f | 0x3400_0000 | offset << 5,
                    _ => r as u32 & 0x81f8_001f | 0x3600_0000 | offset << 5,
                };
            } else if matches!(decode(w), Inst::LoadExclusive { .. } | Inst::StoreExclusive { .. }) {
                // One base and mostly one size, so that some of the pairs fit together.
                w = w & !(0x1f << 5) | 24 << 5;
                if (r >> 48) % 4 != 0 {
                    w = w & !(3 << 30) | 2 << 30;
                }
            } else if matches!(decode(w), Inst::Load { .. } | Inst::Store { .. } | Inst::LoadPair { .. } | Inst::StorePair { .. }) {
                // Bases from the registers that start out as pointers.
                w = w & !(0x1f << 5) | (24 + (r >> 56) as u32 % 6) << 5;
                if w >> 24 & 0x3b == 0x39 {
                    // Unsigned offsets reach far beyond the data. Keep them short.
                    w &= !(0xf80 << 10);
                } else if matches!(decode(w), Inst::Load { addr: Addr::Register { .. }, .. } | Inst::Store { addr: Addr::Register { .. }, .. }) && (r >> 48) % 8 != 0 {
                    // Few random indices are in range, so most become unscaled offsets.
                    w &= !(1 << 21 | 3 << 10);
                }
            }
            if (24..30).contains(&(w & 31)) && (r >> 60) != 0 {
                // Keep most pointers alive, or nearly every run ends in an early fault.
                w ^= 8;
            }
            if !matches!(decode(w), Inst::Float(_) | Inst::Undefined(_)) {
                return w;
            }
        }
    }
}

/// Instructions with fast paths, as the fixed bits and their values. The others are random.
const FLOATS: [(u32, u32); 54] = [
    (0xffa0_0c00, 0x1e20_0400), // fccmp
    (0x9fff_fc00, 0x0ea1_d800), // frecpe, frsqrte
    (0xffa0_0c00, 0x1e20_0800), // two operands
    (0xffa0_fc00, 0x1e20_4800), // fmax
    (0xffa0_0c00, 0x1e20_0c00), // fcsel
    (0xffa0_1fe0, 0x1e20_1000), // fmov of a constant
    (0xffa0_fc07, 0x1e20_2000), // fcmp
    (0xffbc_7c00, 0x1e20_4000), // fmov, fabs, fneg, fsqrt, fcvt
    (0xffbc_7c00, 0x1e24_4000), // frint
    (0x7fa0_fc00, 0x1e20_0000), // conversions from and to general registers
    (0x7fa6_fc00, 0x1e20_0000),
    (0x7fbe_fc00, 0x1e22_0000),
    (0xffff_fc00, 0x9eae_0000),
    (0xffff_fc00, 0x9eaf_0000),
    (0xff80_0000, 0x1f00_0000), // scalar fused multiply and add
    (0x9f20_fc00, 0x0e20_8400), // integer operations on three vectors
    (0x9f20_fc00, 0x0e20_8c00),
    (0x9f20_fc00, 0x0e20_3400),
    (0x9f20_fc00, 0x0e20_3c00),
    (0x9f20_f400, 0x0e20_6400),
    (0x9f20_fc00, 0x0e20_9400),
    (0xbf20_fc00, 0x0e20_9c00),
    (0x9f20_fc00, 0x0e20_1c00), // logic
    (0x9f20_fc00, 0x0e20_1c00),
    (0xbf20_fc00, 0x0e20_d400), // fadd, fsub
    (0xbfa0_fc00, 0x2e20_dc00), // fmul
    (0xbfa0_fc00, 0x2e20_fc00), // fdiv
    (0xbf20_fc00, 0x0e20_cc00), // fmla, fmls
    (0x9f20_fc00, 0x0e20_e400), // comparisons
    (0xbf80_7400, 0x0f80_1000), // fmla and fmls by element
    (0xbf80_f400, 0x0f80_9000), // fmul by element
    (0x9fe0_8400, 0x0e00_0400), // copies
    (0x9fe0_c400, 0x0e00_0400),
    (0xbf20_8c00, 0x0e00_0800), // permutations
    (0xffe0_8400, 0x6e00_0000), // ext
    (0x9ff8_0400, 0x0f00_0400), // constants
    (0x9f80_bc00, 0x0f00_0400), // shifts
    (0x9f80_fc00, 0x0f00_a400), // widening
    (0xbf3f_fc00, 0x0e21_2800), // xtn
    (0xbfbf_fc00, 0x0e21_d800), // scvtf
    (0xbfbf_fc00, 0x0ea1_b800), // fcvtzs
    (0xbfbf_fc00, 0x2ea1_f800), // fsqrt
    (0x9f20_0c00, 0x0e20_0000), // results of another width
    (0x9f20_0c00, 0x0e20_0000),
    (0x9f20_0c00, 0x0e20_0000),
    (0x9f00_0400, 0x0f00_0000), // products by element
    (0x9f00_0400, 0x0f00_0000),
    (0x9f80_0400, 0x0f00_0400), // all shifts
    (0x9f80_e400, 0x0f00_8400), // to half the width
    (0x9f20_0400, 0x0e20_0400), // everything on three vectors
    (0x9f20_0400, 0x0e20_0400),
    (0x9f3e_0c00, 0x0e20_0800), // everything on two
    (0xffe0_8400, 0x2e00_0000), // ext of halves
    (0xbfe0_fc00, 0x0e00_0000), // tbl
];

/// The same for memory: several registers, single lanes and clearing.
const STRUCTURES: [(u32, u32); 7] = [
    (0xbfa0_f000, 0x0c00_7000),
    (0xbfa0_f000, 0x0c80_7000),
    (0xbfa0_b000, 0x0c80_2000),
    (0xbfa0_f000, 0x0c80_a000),
    (0xbfa0_0000, 0x0d00_0000),
    (0xbfa0_0000, 0x0d80_0000),
    (0xffff_ffe0, 0xd50b_7420),
];

/// The scalar forms of conversions.
const FLOAT_LANES: [(u32, u32); 6] =
    [(0xdfff_fc00, 0x5ea1_d800), (0xff80_f400, 0x5f80_9000), (0xff80_b400, 0x5f80_1000), (0xffbf_fc00, 0x5e21_d800), (0xdfbf_fc00, 0x5ea1_b800), (0xffff_fc00, 0x2e20_5800)];

impl Random {
    /// `scratch` is any memory.
    fn float_word(&mut self, scratch: &Memory) -> u32 {
        loop {
            let r = self.next();
            if r >> 60 == 0 {
                // Memory, whose addresses are in registers 24 to 29.
                let (mask, value) = STRUCTURES[(r >> 32) as usize % STRUCTURES.len()];
                let at = 24 + (r >> 40) as u32 % 6;
                if value >> 24 == 0xd5 {
                    return value | at;
                }
                let step = if r >> 50 & 1 != 0 { 31 << 16 } else { r as u32 & 7 << 16 };
                let step = if value >> 23 & 1 != 0 { step } else { 0 };
                return r as u32 & !mask & !(0x3ff << 5 | 31 << 16) & 0xffff_ffff | r as u32 & !mask & 0x7c00 | value | at << 5 | step;
            }
            let i = (r >> 32) as usize % (FLOATS.len() + FLOAT_LANES.len());
            let (mask, value) = FLOATS.iter().chain(&FLOAT_LANES).copied().nth(i).unwrap();
            let mut w = r as u32 & !mask | value;
            if (24..30).contains(&(w & 31)) {
                w ^= 8;
            }
            // Only instructions that exist, or every program would stop at once.
            let mut cpu = Cpu::new(|| 0);
            if interp::execute(&mut cpu, scratch, decode(w)).is_ok() {
                return w;
            }
        }
    }

    /// A vector of floats that are often special, or of anything.
    fn vector(&mut self) -> u128 {
        const SINGLES: [u32; 16] = [
            0, 0x8000_0000, 1, 0x807f_ffff, 0x3f80_0000, 0xbf00_0000, 0x7f80_0000, 0xff80_0000, 0x7fc0_0000, 0xffc1_2345,
            0x7f80_0001, 0x4f00_0000, 0xcf00_0000, 0x4f7f_ffff, 0x5f00_0000, 0x3eff_ffff,
        ];
        const DOUBLES: [u64; 16] = [
            0, 1 << 63, 1, 0x800f_ffff_ffff_ffff, 0x3ff0_0000_0000_0000, 0xbfe0_0000_0000_0000, 0x7ff0_0000_0000_0000,
            0xfff0_0000_0000_0000, 0x7ff8_0000_0000_0000, 0xfff8_1234_5678_9abc, 0x7ff0_0000_0000_0001,
            0x41df_ffff_ffc0_0000, 0xc1e0_0000_0000_0000, 0x41ef_ffff_ffe0_0000, 0x43e0_0000_0000_0000,
            0x47ef_ffff_e000_0000,
        ];
        let mut half = |kind: u64| {
            let r = self.next();
            let pick = |at: u32| SINGLES[(r >> at) as usize % 16] as u64;
            match kind {
                0 => pick(0) | pick(8) << 32,
                1 => DOUBLES[r as usize % 16],
                // Ordinary numbers.
                2 => ((r as i32 >> 12) as f32 / 64.0).to_bits() as u64 | (((r >> 32) as i32 >> 8) as f32 / 256.0).to_bits() as u64 * (1 << 32),
                3 => ((r as i64 >> 28) as f64 / 1024.0).to_bits(),
                _ => r,
            }
        };
        let low = half(0);
        let kind = low.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 61;
        let (a, b) = (half(kind % 5), half(kind % 5));
        (a as u128) << 64 | b as u128
    }
}

const LENGTH: usize = 40;
const EXITS: usize = 8;

/// Runs the same random code on both engines and compares everything the guest can see.
fn compare(seed: u64, floats: bool) {
    let mut random = Random(seed);
    let mut jit = Jit::new().unwrap();
    let (_, mut mem_a) = machine(&[0; (LENGTH + EXITS) * 4]);
    // Half of the runs use the way that hosts without a memory window need.
    let window = seed & 8 != 0;
    let mem = if window { Memory::new() } else { Memory::without_window() };
    let (_, mut mem_b) = machine_with(mem, &[0; (LENGTH + EXITS) * 4]);
    let (mut finished, mut faulted) = (0, 0);
    for round in 0..5_000 {
        let mut words: Vec<u32> = (0..LENGTH)
            .map(|i| if floats && i % 4 != 0 { random.float_word(&mut mem_a) } else { random.word() })
            .collect();
        words.extend([0xd400_0001; EXITS]);
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        for mem in [&mut mem_a, &mut mem_b] {
            mem.write_forced(CODE, &code).unwrap();
        }
        let mut a = Cpu::new(|| 0);
        a.pc = CODE;
        for i in 0..32 {
            a.x[i] = if (24..30).contains(&i) { DATA + 0x1000 + random.next() % 0x2000 } else { random.value() };
            a.v[i] = random.vector();
        }
        if floats && round % 8 == 0 {
            // Default NaNs, flushing to zero and the rounding mode.
            a.fpcr = random.next() as u32 & 0xf << 22;
        }
        if floats && round % 8 % 3 == 1 {
            // Those that compiled code knows.
            a.fpcr = random.next() as u32 & 3 << 24;
        }
        a.flags = renegadecpu::Flags::from_nzcv(random.next() as u32 & 15);
        let data: Vec<u8> = (0..DATA_SIZE).map(|_| random.next() as u8).collect();
        mem_a.write_bytes(DATA, &data).unwrap();
        mem_b.write_bytes(DATA, &data).unwrap();
        let mut b = a.clone();

        // An odd limit now and then also covers stopping inside a block.
        let limit = if round % 4 == 0 { random.next() % 40 } else { 1000 };
        let stop_a = interp::run(&mut a, &mut mem_a, limit);
        let stop_b = jit.run(&mut b, &mut mem_b, limit);
        let context = || words.iter().map(|w| format!("{w:08x} {:?}\n", decode(*w))).collect::<String>();
        assert_eq!(stop_a, stop_b, "round {round}\n{}", context());
        assert_eq!(a.pc, b.pc, "round {round}\n{}", context());
        if matches!(stop_a, Some(Stop::Svc(_))) {
            // After a fault or a time slice, compiled code may not have saved flags that nothing reads.
            assert_eq!(a.flags, b.flags, "round {round}\n{}", context());
        }
        assert_eq!(a.x, b.x, "round {round}\n{}", context());
        let other: Vec<_> = (0..32).filter(|&i| a.v[i] != b.v[i]).map(|i| format!("v{i} {:032x} {:032x}\n", a.v[i], b.v[i])).collect();
        assert!(other.is_empty(), "round {round}, fpcr {:x}\n{}{}", a.fpcr, other.concat(), context());
        let (mut out_a, mut out_b) = (data.clone(), data);
        mem_a.read_bytes(DATA, &mut out_a).unwrap();
        mem_b.read_bytes(DATA, &mut out_b).unwrap();
        assert!(out_a == out_b, "memory differs, round {round}\n{}", context());
        match stop_a {
            Some(Stop::Svc(_)) => finished += 1,
            Some(Stop::Fault(_)) => faulted += 1,
            _ => {}
        }
    }
    assert!(finished > 1000 && (floats || faulted > 250), "the mix is off: {finished} finished, {faulted} faulted");
}

#[test]
fn jit_matches_interpreter_1() {
    compare(0x9e37_79b9_7f4a_7c15, false);
}

#[test]
fn jit_matches_interpreter_2() {
    compare(0xbf58_476d_1ce4_e5b9, false);
}

#[test]
fn jit_matches_interpreter_3() {
    compare(0x94d0_49bb_1331_11eb, false);
}

#[test]
fn jit_matches_interpreter_4() {
    compare(0xd6e8_feb8_6659_fd93, false);
}

#[test]
fn jit_matches_interpreter_on_floats_1() {
    compare(0xa076_1d64_78bd_642f, true);
}

#[test]
fn jit_matches_interpreter_on_floats_2() {
    compare(0xe703_7ed1_a0b4_28db, true);
}

#[test]
fn jit_matches_interpreter_on_floats_3() {
    compare(0x8ebc_6af0_9c88_c6e3, true);
}

#[test]
fn jit_matches_interpreter_on_floats_4() {
    compare(0x5899_65cc_7537_4cc3, true);
}

/// Every line of vector.txt has the operands, the old destination, the result and the instruction.
#[test]
fn vector_known_answers() {
    let code = include_bytes!("guest/vector.bin");
    let lines: Vec<&str> = include_str!("guest/vector.txt").lines().collect();
    assert_eq!(code.len(), lines.len() * 4);
    let (_, mem) = machine(&[0; 8]);
    let mut jit = Jit::new().unwrap();
    let mut wrong = Vec::new();
    for (line, word) in lines.iter().zip(code.chunks(4)) {
        let mut fields = line.splitn(5, ' ');
        let mut value = || u128::from_str_radix(fields.next().unwrap(), 16).unwrap();
        let mut cpu = Cpu::new(|| 0);
        (cpu.v[1], cpu.v[2], cpu.v[3]) = (value(), value(), value());
        cpu.x[1] = cpu.v[1] as u64;
        let (a, b, d, expected) = (cpu.v[1], cpu.v[2], cpu.v[3], value());
        let word = u32::from_le_bytes(word.try_into().unwrap());
        let mut compiled = cpu.clone();
        let outcome = interp::execute(&mut cpu, &mem, decode(word));
        mem.write_forced(CODE, &[word, 0xd400_0001].map(u32::to_le_bytes).concat()).unwrap();
        compiled.pc = CODE;
        let stop = jit.run(&mut compiled, &mem, 2);
        assert_eq!((stop, compiled.v, compiled.fpsr), (Some(Stop::Svc(0)), cpu.v, cpu.fpsr), "jit: {line}");
        assert_eq!((compiled.x[3], compiled.flags), (cpu.x[3], cpu.flags), "jit: {line}");
        let name = fields.next().unwrap();
        let got = if name.starts_with("fcmp") || name.starts_with("fccmp") {
            let f = cpu.flags;
            (f.n as u128) << 3 | (f.z as u128) << 2 | (f.c as u128) << 1 | f.v as u128
        } else if name.contains(" x3,") || name.contains(" w3,") {
            cpu.x[3] as u128
        } else {
            cpu.v[3]
        };
        if outcome.is_err() || got != expected {
            wrong.push(format!("{name}\n  {a:032x}\n  {b:032x}\n  {d:032x}\n  got  {:032x} {outcome:?}\n  want {expected:032x}", got));
        }
    }
    assert!(wrong.is_empty(), "{} of {} are wrong:\n{}", wrong.len(), lines.len(), wrong.join("\n"));
}
