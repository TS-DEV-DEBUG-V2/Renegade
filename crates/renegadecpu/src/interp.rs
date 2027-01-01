// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/interp.rs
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

//! The portable interpreter. It defines the behaviour every JIT is tested against.

use std::sync::atomic::{fence, Ordering};

use crate::decode::{decode, Addr, Binary, Field, Inst, Kind, Logic, Operand, Shift, Unary, Wide};
use crate::mem::{Fault, Memory};
use crate::{Cpu, Exclusive, Flags, Stop, SP};

pub(crate) const NZCV: u16 = 0xda10;
pub(crate) const FPCR: u16 = 0xda20;
pub(crate) const FPSR: u16 = 0xda21;
pub(crate) const TPIDR: u16 = 0xde82;
pub(crate) const TPIDRRO: u16 = 0xde83;
const CTR: u16 = 0xd801;
const DCZID: u16 = 0xd807;
pub(crate) const CNTFRQ: u16 = 0xdf00;
pub(crate) const CNTPCT: u16 = 0xdf01;
const CNTVCT: u16 = 0xdf02;

const COUNTER_HZ: u64 = 19_200_000;
const CACHE_LINE: u64 = 64;

impl From<Fault> for Stop {
    fn from(fault: Fault) -> Stop {
        Stop::Fault(fault)
    }
}

/// Runs up to `limit` instructions. `None` means that the limit was reached.
pub fn run(cpu: &mut Cpu, mem: &Memory, limit: u64) -> Option<Stop> {
    if cpu.is_32 {
        return crate::arm32::run(cpu, mem, limit);
    }
    for _ in 0..limit {
        let word = match mem.read(cpu.pc) {
            Ok(bytes) => u32::from_le_bytes(bytes),
            Err(fault) => return Some(Stop::Fault(fault)),
        };
        if let Err(stop) = execute(cpu, mem, decode(word)) {
            return Some(stop);
        }
    }
    None
}

fn trunc(wide: bool, v: u64) -> u64 {
    if wide { v } else { v as u32 as u64 }
}

pub fn shift(wide: bool, v: u64, kind: Shift, amount: u32) -> u64 {
    if wide {
        match kind {
            Shift::Lsl => v << amount,
            Shift::Lsr => v >> amount,
            Shift::Asr => ((v as i64) >> amount) as u64,
            Shift::Ror => v.rotate_right(amount),
        }
    } else {
        let v = v as u32;
        (match kind {
            Shift::Lsl => v << amount,
            Shift::Lsr => v >> amount,
            Shift::Asr => ((v as i32) >> amount) as u32,
            Shift::Ror => v.rotate_right(amount),
        }) as u64
    }
}

fn extend(v: u64, option: u8, amount: u8) -> u64 {
    let v = match option {
        0 => v as u8 as u64,
        1 => v as u16 as u64,
        2 => v as u32 as u64,
        4 => v as i8 as u64,
        5 => v as i16 as u64,
        6 => v as i32 as u64,
        _ => v,
    };
    v << amount
}

/// a + b + carry. Subtraction passes !b and a carry of 1.
fn add(wide: bool, a: u64, b: u64, carry: bool) -> (u64, Flags) {
    if wide {
        let sum = a as u128 + b as u128 + carry as u128;
        let r = sum as u64;
        (r, Flags { n: (r as i64) < 0, z: r == 0, c: sum >> 64 != 0, v: ((a ^ r) & (b ^ r)) >> 63 != 0 })
    } else {
        let (a, b) = (a as u32, b as u32);
        let sum = a as u64 + b as u64 + carry as u64;
        let r = sum as u32;
        (r as u64, Flags { n: (r as i32) < 0, z: r == 0, c: sum >> 32 != 0, v: ((a ^ r) & (b ^ r)) >> 31 != 0 })
    }
}

fn crc32(mut crc: u32, data: u64, bytes: u32, poly: u32) -> u32 {
    for i in 0..bytes {
        crc ^= (data >> (i * 8)) as u8 as u32;
        for _ in 0..8 {
            crc = crc >> 1 ^ if crc & 1 != 0 { poly } else { 0 };
        }
    }
    crc
}

impl Cpu {
    /// Register 31 reads as zero.
    #[inline(always)]
    pub(crate) fn r(&self, i: u8) -> u64 {
        if i == 31 { 0 } else { self.x[i as usize] }
    }

    #[inline(always)]
    pub(crate) fn set(&mut self, i: u8, v: u64) {
        if i != 31 {
            self.x[i as usize] = v;
        }
    }

    fn operand(&self, wide: bool, op: Operand) -> u64 {
        match op {
            Operand::Imm(v) => v,
            Operand::Shifted { rm, shift: kind, amount } => shift(wide, self.r(rm), kind, amount as u32),
            Operand::Extended { rm, option, amount } => extend(self.r(rm), option, amount),
        }
    }

    /// The address, and the new base for the write-back forms.
    fn address(&self, rn: u8, addr: Addr) -> (u64, Option<u64>) {
        let base = self.x[rn as usize];
        match addr {
            Addr::Offset(o) => (base.wrapping_add(o as u64), None),
            Addr::Pre(o) => (base.wrapping_add(o as u64), Some(base.wrapping_add(o as u64))),
            Addr::Post(o) => (base, Some(base.wrapping_add(o as u64))),
            Addr::Register { rm, option, amount } => (base.wrapping_add(extend(self.r(rm), option, amount)), None),
        }
    }

    fn set_loaded(&mut self, rt: u8, size: u8, kind: Kind, v: u128) {
        match kind {
            Kind::Vector => self.v[rt as usize] = v,
            Kind::Int => self.set(rt, v as u64),
            Kind::Signed { to64 } => {
                let unused = 64 - (8 << size);
                let v = ((v as u64) << unused) as i64 >> unused;
                self.set(rt, trunc(to64, v as u64));
            }
        }
    }

    fn stored(&self, rt: u8, vector: bool) -> u128 {
        if vector { self.v[rt as usize] } else { self.r(rt) as u128 }
    }
}

fn load(mem: &Memory, addr: u64, size: u8) -> Result<u128, Fault> {
    Ok(match size {
        0 => u8::from_le_bytes(mem.read(addr)?) as u128,
        1 => u16::from_le_bytes(mem.read(addr)?) as u128,
        2 => u32::from_le_bytes(mem.read(addr)?) as u128,
        3 => u64::from_le_bytes(mem.read(addr)?) as u128,
        _ => u128::from_le_bytes(mem.read(addr)?),
    })
}

fn store(mem: &Memory, addr: u64, size: u8, v: u128) -> Result<(), Fault> {
    match size {
        0 => mem.write(addr, (v as u8).to_le_bytes()),
        1 => mem.write(addr, (v as u16).to_le_bytes()),
        2 => mem.write(addr, (v as u32).to_le_bytes()),
        3 => mem.write(addr, (v as u64).to_le_bytes()),
        _ => mem.write(addr, v.to_le_bytes()),
    }
}

/// Two registers as one little-endian value of twice the size.
fn join(size: u8, low: u64, high: u64) -> u128 {
    let width = 8u32 << size;
    (low as u128 & ((1 << width) - 1)) | (high as u128) << width
}

/// Runs one instruction and moves PC. State is unchanged if it faults.
pub fn execute(cpu: &mut Cpu, mem: &Memory, inst: Inst) -> Result<(), Stop> {
    let pc = cpu.pc;
    let mut next = pc.wrapping_add(4);
    match inst {
        Inst::Adr { page, rd, offset } => {
            let base = if page { pc & !0xfff } else { pc };
            cpu.set(rd, base.wrapping_add(offset as u64));
        }
        Inst::AddSub { wide, sub, set, sp, rd, rn, op } => {
            let a = if sp { cpu.x[rn as usize] } else { cpu.r(rn) };
            let b = cpu.operand(wide, op);
            let (r, flags) = add(wide, a, if sub { !b } else { b }, sub);
            if set {
                cpu.flags = flags;
            }
            if sp && !set {
                cpu.x[rd as usize] = r;
            } else {
                cpu.set(rd, r);
            }
        }
        Inst::AddSubCarry { wide, sub, set, rd, rn, rm } => {
            let b = cpu.r(rm);
            let (r, flags) = add(wide, cpu.r(rn), if sub { !b } else { b }, cpu.flags.c);
            if set {
                cpu.flags = flags;
            }
            cpu.set(rd, r);
        }
        Inst::Logic { wide, kind, invert, set, rd, rn, op } => {
            let b = cpu.operand(wide, op);
            let (a, b) = (cpu.r(rn), if invert { !b } else { b });
            let r = trunc(wide, match kind {
                Logic::And => a & b,
                Logic::Orr => a | b,
                Logic::Eor => a ^ b,
            });
            if set {
                let sign = if wide { 63 } else { 31 };
                cpu.flags = Flags { n: r >> sign != 0, z: r == 0, c: false, v: false };
            }
            if matches!(op, Operand::Imm(_)) && !set {
                cpu.x[rd as usize] = r;
            } else {
                cpu.set(rd, r);
            }
        }
        Inst::MoveWide { wide, kind, rd, imm, shift } => {
            let v = (imm as u64) << shift;
            let r = match kind {
                Wide::Neg => !v,
                Wide::Zero => v,
                Wide::Keep => cpu.r(rd) & !(0xffff << shift) | v,
            };
            cpu.set(rd, trunc(wide, r));
        }
        Inst::Bitfield { wide, kind, rd, rn, immr, imms } => {
            let bits = if wide { 64 } else { 32 };
            let (r, s) = (immr as u32, imms as u32);
            // The low `width` bits of the shifted source land at `at`.
            let (field, width, at) =
                if s >= r { (cpu.r(rn) >> r, s - r + 1, 0) } else { (cpu.r(rn), s + 1, bits - r) };
            let mask = u64::MAX >> (64 - width);
            let field = field & mask;
            let v = match kind {
                Field::Unsigned => field << at,
                Field::Signed => (((field << (64 - width)) as i64 >> (64 - width)) << at) as u64,
                Field::Insert => cpu.r(rd) & !(mask << at) | field << at,
            };
            cpu.set(rd, trunc(wide, v));
        }
        Inst::Extract { wide, rd, rn, rm, lsb } => {
            let r = if wide {
                ((cpu.r(rn) as u128) << 64 | cpu.r(rm) as u128) >> lsb
            } else {
                (cpu.r(rn) as u32 as u128) << 32 >> lsb | (cpu.r(rm) as u32 >> lsb) as u128
            };
            cpu.set(rd, trunc(wide, r as u64));
        }
        Inst::CondCompare { wide, sub, rn, op, nzcv, cond } => {
            cpu.flags = if cpu.flags.holds(cond) {
                let b = cpu.operand(wide, op);
                add(wide, cpu.r(rn), if sub { !b } else { b }, sub).1
            } else {
                Flags::from_nzcv(nzcv as u32)
            };
        }
        Inst::CondSelect { wide, invert, increment, rd, rn, rm, cond } => {
            let r = if cpu.flags.holds(cond) {
                cpu.r(rn)
            } else {
                let v = cpu.r(rm);
                (if invert { !v } else { v }).wrapping_add(increment as u64)
            };
            cpu.set(rd, trunc(wide, r));
        }
        Inst::Unary { wide, op, rd, rn } => {
            let v = cpu.r(rn);
            let low = v as u32;
            let r = match op {
                Unary::Rbit if wide => v.reverse_bits(),
                Unary::Rbit => low.reverse_bits() as u64,
                Unary::Rev16 => trunc(wide, (v & 0x00ff_00ff_00ff_00ff) << 8 | v >> 8 & 0x00ff_00ff_00ff_00ff),
                Unary::Rev32 => trunc(wide, v.swap_bytes().rotate_right(32)),
                Unary::Rev64 => v.swap_bytes(),
                Unary::Clz if wide => v.leading_zeros() as u64,
                Unary::Clz => low.leading_zeros() as u64,
                Unary::Cls if wide => ((v ^ ((v as i64) >> 1) as u64) << 1 | 1).leading_zeros() as u64,
                Unary::Cls => ((low ^ ((low as i32) >> 1) as u32) << 1 | 1).leading_zeros() as u64,
            };
            cpu.set(rd, r);
        }
        Inst::Binary { wide, op, rd, rn, rm } => {
            let (a, b) = (cpu.r(rn), cpu.r(rm));
            let r = match op {
                Binary::Udiv => trunc(wide, a).checked_div(trunc(wide, b)).unwrap_or(0),
                Binary::Sdiv if b as i64 == 0 || (!wide && b as i32 == 0) => 0,
                Binary::Sdiv if wide => (a as i64).wrapping_div(b as i64) as u64,
                Binary::Sdiv => (a as i32).wrapping_div(b as i32) as u32 as u64,
                Binary::Shift(kind) => shift(wide, a, kind, b as u32 & if wide { 63 } else { 31 }),
                Binary::Crc32 { size, castagnoli } => {
                    let poly = if castagnoli { 0x82f6_3b78 } else { 0xedb8_8320 };
                    crc32(a as u32, b, 1 << size, poly) as u64
                }
            };
            cpu.set(rd, r);
        }
        Inst::MulAdd { wide, sub, rd, rn, rm, ra } => {
            let product = cpu.r(rn).wrapping_mul(cpu.r(rm));
            let a = cpu.r(ra);
            cpu.set(rd, trunc(wide, if sub { a.wrapping_sub(product) } else { a.wrapping_add(product) }));
        }
        Inst::MulAddLong { signed, sub, rd, rn, rm, ra } => {
            let (n, m) = (cpu.r(rn) as u32, cpu.r(rm) as u32);
            let product = if signed { (n as i32 as i64 * m as i32 as i64) as u64 } else { n as u64 * m as u64 };
            let a = cpu.r(ra);
            cpu.set(rd, if sub { a.wrapping_sub(product) } else { a.wrapping_add(product) });
        }
        Inst::MulHigh { signed, rd, rn, rm } => {
            let (n, m) = (cpu.r(rn), cpu.r(rm));
            let product = if signed { (n as i64 as i128 * m as i64 as i128) as u128 } else { n as u128 * m as u128 };
            cpu.set(rd, (product >> 64) as u64);
        }

        Inst::Branch { link, offset } => {
            if link {
                cpu.x[30] = next;
            }
            next = pc.wrapping_add(offset as u64);
        }
        Inst::BranchCond { cond, offset } => {
            if cpu.flags.holds(cond) {
                next = pc.wrapping_add(offset as u64);
            }
        }
        Inst::BranchZero { wide, nonzero, rt, offset } => {
            if (trunc(wide, cpu.r(rt)) != 0) == nonzero {
                next = pc.wrapping_add(offset as u64);
            }
        }
        Inst::BranchBit { nonzero, bit, rt, offset } => {
            if (cpu.r(rt) >> bit & 1 != 0) == nonzero {
                next = pc.wrapping_add(offset as u64);
            }
        }
        Inst::BranchReg { link, rn } => {
            let target = cpu.r(rn);
            if link {
                cpu.x[30] = next;
            }
            next = target;
        }

        Inst::Load { size, kind, rt, rn, addr } => {
            let (at, base) = cpu.address(rn, addr);
            let v = load(mem, at, size)?;
            if let Some(base) = base {
                cpu.x[rn as usize] = base;
            }
            cpu.set_loaded(rt, size, kind, v);
        }
        Inst::Store { size, vector, rt, rn, addr } => {
            let (at, base) = cpu.address(rn, addr);
            store(mem, at, size, cpu.stored(rt, vector))?;
            if let Some(base) = base {
                cpu.x[rn as usize] = base;
            }
        }
        Inst::LoadLiteral { size, kind, rt, offset } => {
            let v = load(mem, pc.wrapping_add(offset as u64), size)?;
            cpu.set_loaded(rt, size, kind, v);
        }
        Inst::LoadPair { size, kind, rt, rt2, rn, addr } => {
            let (at, base) = cpu.address(rn, addr);
            let first = load(mem, at, size)?;
            let second = load(mem, at.wrapping_add(1 << size), size)?;
            if let Some(base) = base {
                cpu.x[rn as usize] = base;
            }
            cpu.set_loaded(rt, size, kind, first);
            cpu.set_loaded(rt2, size, kind, second);
        }
        Inst::StorePair { size, vector, rt, rt2, rn, addr } => {
            let (at, base) = cpu.address(rn, addr);
            let bytes = 1usize << size;
            let mut data = [0; 32];
            data[..16].copy_from_slice(&cpu.stored(rt, vector).to_le_bytes());
            let second = cpu.stored(rt2, vector).to_le_bytes();
            data[bytes..bytes * 2].copy_from_slice(&second[..bytes]);
            match size {
                2 => mem.write::<8>(at, data[..8].try_into().unwrap())?,
                3 => mem.write::<16>(at, data[..16].try_into().unwrap())?,
                _ => mem.write::<32>(at, data)?,
            }
            if let Some(base) = base {
                cpu.x[rn as usize] = base;
            }
        }
        Inst::LoadExclusive { size, pair, rt, rt2, rn } => {
            let at = cpu.x[rn as usize];
            let v = load(mem, at, size + pair as u8)?;
            cpu.exclusive = Exclusive { at, bytes: 1 << (size + pair as u8), value: v };
            if pair {
                let width = 8u32 << size;
                cpu.set(rt, (v & ((1 << width) - 1)) as u64);
                cpu.set(rt2, (v >> width) as u64);
            } else {
                cpu.set(rt, v as u64);
            }
        }
        Inst::StoreExclusive { size, pair, rs, rt, rt2, rn } => {
            let at = cpu.x[rn as usize];
            let total = size + pair as u8;
            let last = cpu.exclusive;
            let v = if pair { join(size, cpu.r(rt), cpu.r(rt2)) } else { cpu.r(rt) as u128 };
            // Others may write in between, so this has to be one step.
            let held = last.at == at && last.bytes == 1 << total && mem.compare_exchange(at, last.bytes, last.value, v)?;
            cpu.exclusive = Exclusive::default();
            cpu.set(rs, !held as u64);
        }

        Inst::Svc(n) => {
            cpu.pc = next;
            return Err(Stop::Svc(n));
        }
        Inst::Brk(n) => return Err(Stop::Break(n)),
        Inst::Nop => {}
        Inst::Barrier => fence(Ordering::SeqCst),
        Inst::StoreRelease { size, rt, rn } => {
            store(mem, cpu.x[rn as usize], size, cpu.r(rt) as u128)?;
            fence(Ordering::SeqCst);
        }
        Inst::ClearExclusive => cpu.exclusive = Exclusive::default(),
        Inst::ZeroCacheLine { rt } => mem.write(cpu.r(rt) & !(CACHE_LINE - 1), [0; CACHE_LINE as usize])?,
        Inst::ReadSystem { reg, rt } => {
            let v = match reg {
                NZCV => (cpu.flags.nzcv() as u64) << 28,
                FPCR => cpu.fpcr as u64,
                FPSR => cpu.fpsr as u64,
                TPIDR => cpu.tpidr,
                TPIDRRO => cpu.tpidrro,
                // 64-byte cache lines, like the Cortex-A57.
                CTR => 0x8444_c004,
                DCZID => 4,
                CNTFRQ => COUNTER_HZ,
                CNTPCT | CNTVCT => (cpu.counter)(),
                _ => return Err(Stop::Undefined(0xd530_0000 | (reg as u32) << 5 | rt as u32)),
            };
            cpu.set(rt, v);
        }
        Inst::WriteSystem { reg, rt } => {
            let v = cpu.r(rt);
            match reg {
                NZCV => cpu.flags = Flags::from_nzcv((v >> 28) as u32 & 15),
                FPCR => cpu.fpcr = v as u32,
                FPSR => cpu.fpsr = v as u32,
                TPIDR => cpu.tpidr = v,
                _ => return Err(Stop::Undefined(0xd510_0000 | (reg as u32) << 5 | rt as u32)),
            }
        }
        Inst::Float(w) => crate::float::execute(cpu, mem, w)?,
        Inst::Undefined(w) if cpu.is_32 => crate::arm32::execute_rare(cpu, mem, w)?,
        Inst::Undefined(w) => return Err(Stop::Undefined(w)),
    }
    cpu.pc = next;
    Ok(())
}

const _: () = assert!(SP == 31);
