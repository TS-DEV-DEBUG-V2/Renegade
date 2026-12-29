// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/emit.rs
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

//! Turns one block of ARM64 into x86-64.

use std::collections::HashMap;
use std::mem::offset_of;

use super::asm::{cc, Alu, Asm, Jump, R12, R13, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use super::vector::Features;
use super::{interpret, JumpEntry, JUMP_CACHE_LEN};
use crate::decode::{decode, Addr, Binary, Field, Inst, Kind, Logic, Operand, Shift, Unary, Wide};
use crate::mem::{Memory, ADDR_BITS, L2_BITS, PAGE_BITS, PAGE_SIZE};
use crate::{Cpu, Flags};

const MAX_BLOCK: usize = 64;
/// Host registers that hold guest registers.
const POOL: [u8; 9] = [RBP, RSI, RDI, 8, 9, 10, 11, 14, 15];

const PC: i32 = offset_of!(Cpu, pc) as i32;
const BUDGET: i32 = offset_of!(Cpu, budget) as i32;
pub(super) const FPCR: i32 = offset_of!(Cpu, fpcr) as i32;
pub(super) const FLAG_N: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, n)) as i32;
pub(super) const FLAG_Z: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, z)) as i32;
pub(super) const FLAG_C: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, c)) as i32;
pub(super) const FLAG_V: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, v)) as i32;

fn x(guest: u8) -> i32 {
    offset_of!(Cpu, x) as i32 + guest as i32 * 8
}

pub(super) fn v(guest: u8) -> i32 {
    offset_of!(Cpu, v) as i32 + guest as i32 * 16
}

/// The instructions of the block at `pc`. Empty if the first one is not readable.
pub fn fetch(mem: &Memory, pc: u64) -> Vec<u32> {
    let mut words = Vec::new();
    while words.len() < MAX_BLOCK {
        let Ok(bytes) = mem.read(pc.wrapping_add(words.len() as u64 * 4)) else { break };
        let word = u32::from_le_bytes(bytes);
        words.push(word);
        if ends_block(&decode(word)) {
            break;
        }
    }
    words
}

fn ends_block(inst: &Inst) -> bool {
    use Inst::*;
    matches!(
        inst,
        Branch { .. } | BranchCond { .. } | BranchZero { .. } | BranchBit { .. } | BranchReg { .. } | Svc(_) | Brk(_)
            | Undefined(_)
    )
}

/// What the host flags hold, when they still match the guest's.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum HostFlags {
    Unknown,
    /// Carry means the same on both.
    Add,
    /// The host carry is a borrow, the opposite of the guest's.
    Sub,
}

#[derive(Clone, Copy, Default)]
struct Slot {
    guest: Option<u8>,
    dirty: bool,
    used: usize,
}

/// A slow path, placed after the block so that the usual case falls through.
struct Cold {
    jumps: Vec<Jump>,
    /// Accesses that come here if they fault.
    sites: Vec<u64>,
    save: Vec<(u8, u8)>,
    reload: Vec<(u8, u8)>,
    word: u32,
    pc: u64,
    resume: u64,
}

pub(super) struct Block {
    pub(super) a: Asm,
    slots: [Slot; POOL.len()],
    /// Number of the current instruction, from 1. Registers it uses are not evicted.
    now: usize,
    pub(super) flags: HostFlags,
    pub(super) features: Features,
    direct: bool,
    sites: Vec<(u64, u64)>,
    cold: Vec<Cold>,
    leave: u64,
}

/// Compiles the block at `pc` for the host address `at`. Also returns accesses that may fault, with their slow paths.
#[allow(clippy::too_many_arguments)]
pub fn block(
    words: &[u32],
    pc: u64,
    at: u64,
    leave: u64,
    jump_cache: u64,
    blocks: &HashMap<u64, u64>,
    features: Features,
    direct: bool,
    flags_wanted: &dyn Fn(u64) -> bool,
) -> (Vec<u8>, Vec<(u64, u64)>) {
    let mut b = Block {
        a: Asm::new(at),
        slots: Default::default(),
        now: 0,
        flags: HostFlags::Unknown,
        features,
        direct,
        sites: Vec::new(),
        cold: Vec::new(),
        leave,
    };
    let insts: Vec<Inst> = words.iter().map(|&w| decode(w)).collect();

    #[cfg(feature = "profile")]
    {
        b.a.mov_imm(RAX, super::profile::counter(pc, words));
        b.a.alu_mem_imm(Alu::Add, RAX, 0, 1);
    }
    b.a.alu_mem_imm(Alu::Sub, RBX, BUDGET, words.len() as i32);
    let out_of_budget = b.a.jump_if(cc::S);

    let resolve = |target: u64| if target == pc { Some(at) } else { blocks.get(&target).copied() };
    let mut ended = false;
    for (i, inst) in insts.iter().enumerate() {
        let here = pc.wrapping_add(i as u64 * 4);
        let next = here.wrapping_add(4);
        b.now = i + 1;
        match *inst {
            Inst::Branch { link, offset } => {
                if link {
                    b.set_const(30, next);
                }
                b.flush();
                let target = here.wrapping_add(offset as u64);
                b.exit_to(target, resolve(target));
            }
            Inst::BranchCond { cond, offset } => {
                b.flush();
                let cond = b.condition(cond);
                b.branch(cond, here.wrapping_add(offset as u64), next, resolve);
            }
            Inst::BranchZero { wide, nonzero, rt, offset } => {
                b.get(RAX, rt, false);
                b.flush();
                b.a.test(wide, RAX, RAX);
                let cond = if nonzero { cc::NE } else { cc::E };
                b.branch(Some(cond), here.wrapping_add(offset as u64), next, resolve);
            }
            Inst::BranchBit { nonzero, bit, rt, offset } => {
                b.get(RAX, rt, false);
                b.flush();
                b.a.rr(true, &[0x0f, 0xba], 4, RAX);
                b.a.byte(bit);
                let cond = if nonzero { cc::B } else { cc::AE };
                b.branch(Some(cond), here.wrapping_add(offset as u64), next, resolve);
            }
            Inst::BranchReg { link, rn } => {
                b.get(RAX, rn, false);
                if link {
                    b.set_const(30, next);
                }
                b.flush();
                b.exit_indirect(jump_cache);
            }
            Inst::Svc(_) | Inst::Brk(_) | Inst::Undefined(_) => {
                b.flush();
                b.call_interpreter(words[i], here);
                b.leave_block();
            }
            _ => {
                let live = flags_live(&insts[i + 1..], here.wrapping_add(4), flags_wanted);
                let fast = match *inst {
                    Inst::Float(w) => b.vector(w, here),
                    _ => b.simple(inst, here, live) || b.memory(inst, words[i], here),
                };
                if !fast {
                    b.fallback(words[i], here);
                }
                continue;
            }
        }
        ended = true;
    }
    if !ended {
        b.flush();
        let target = pc.wrapping_add(words.len() as u64 * 4);
        b.exit_to(target, resolve(target));
    }

    b.a.land(out_of_budget);
    b.a.alu_mem_imm(Alu::Add, RBX, BUDGET, words.len() as i32);
    b.set_pc(pc);
    b.leave_block();
    b.emit_cold();
    (b.a.code, b.sites)
}

/// Whether code at `pc` may use the flags it starts with. Looks at a few instructions only.
pub fn flags_wanted(mem: &Memory, pc: u64) -> bool {
    const LOOK: u64 = 12;
    let words = (0..LOOK).map_while(|i| mem.read(pc.wrapping_add(i * 4)).ok());
    let insts: Vec<Inst> = words.map(|w| decode(u32::from_le_bytes(w))).collect();
    // Memory accesses can fault, but then the flags that the guest set last are dead anyway.
    let kept: Vec<Inst> = insts
        .into_iter()
        .filter(|i| !matches!(i, Inst::Load { .. } | Inst::LoadPair { .. } | Inst::Store { .. } | Inst::StorePair { .. }))
        .collect();
    flags_live(&kept, pc, &|_| true)
}

/// Whether flags set just before `rest` can still be seen.
///
/// `wanted` tells the same for the start of another block. A block that ends in a branch only passes them on.
fn flags_live(rest: &[Inst], at: u64, wanted: &dyn Fn(u64) -> bool) -> bool {
    for (i, inst) in rest.iter().enumerate() {
        let here = at.wrapping_add(i as u64 * 4);
        let target = |offset: &i64| here.wrapping_add(*offset as u64);
        match inst {
            Inst::AddSub { set: true, .. } | Inst::Logic { set: true, .. } => return false,
            Inst::AddSub { .. } | Inst::Logic { .. } | Inst::Adr { .. } | Inst::MoveWide { .. } => {}
            Inst::Bitfield { .. } | Inst::Extract { .. } | Inst::MulAdd { .. } | Inst::MulAddLong { .. } => {}
            Inst::MulHigh { .. } | Inst::Unary { .. } | Inst::Binary { .. } | Inst::Nop => {}
            // The host flags still hold what this needs, so only what comes after matters.
            // Except for unsigned higher and its opposite, which additions leave to the saved ones.
            Inst::BranchCond { cond, offset } if i == 0 && cond >> 1 != 4 => return wanted(target(offset)) || wanted(here.wrapping_add(4)),
            Inst::Branch { offset, .. } => return wanted(target(offset)),
            // Readers, exits, and anything that can stop the guest here.
            _ => return true,
        }
    }
    true
}

fn shift_digit(kind: Shift) -> u8 {
    match kind {
        Shift::Lsl => 4,
        Shift::Lsr => 5,
        Shift::Asr => 7,
        Shift::Ror => 1,
    }
}

impl Block {
    // Guest registers. These only emit moves, so the host flags survive them.

    /// The host register for `guest`. Without `load` its content is undefined and the caller has to write it.
    pub(super) fn host(&mut self, guest: u8, load: bool) -> u8 {
        let now = self.now;
        if let Some(i) = self.slots.iter().position(|s| s.guest == Some(guest)) {
            self.slots[i].used = now;
            return POOL[i];
        }
        let i = (0..POOL.len()).min_by_key(|&i| self.slots[i].used).unwrap();
        assert!(self.slots[i].used < now, "one instruction uses too many registers");
        if let Slot { guest: Some(old), dirty: true, .. } = self.slots[i] {
            self.a.store(RBX, x(old), POOL[i]);
        }
        self.slots[i] = Slot { guest: Some(guest), dirty: false, used: now };
        if load {
            self.a.load(POOL[i], RBX, x(guest));
        }
        POOL[i]
    }

    pub(super) fn mark_dirty(&mut self, guest: u8) {
        let slot = self.slots.iter_mut().find(|s| s.guest == Some(guest)).expect("register is cached");
        slot.dirty = true;
    }

    /// Copies a guest register to a scratch register. Register 31 is SP if `sp`, otherwise zero.
    pub(super) fn get(&mut self, dst: u8, guest: u8, sp: bool) {
        if guest == 31 && !sp {
            self.a.mov_imm(dst, 0);
        } else {
            let src = self.host(guest, true);
            self.a.mov(true, dst, src);
        }
    }

    fn set(&mut self, guest: u8, src: u8, sp: bool) {
        if guest != 31 || sp {
            let dst = self.host(guest, false);
            self.a.mov(true, dst, src);
            self.mark_dirty(guest);
        }
    }

    fn set_const(&mut self, guest: u8, value: u64) {
        if guest != 31 {
            let dst = self.host(guest, false);
            self.a.mov_imm(dst, value);
            self.mark_dirty(guest);
        }
    }

    pub(super) fn cached(&self, dirty_only: bool) -> Vec<(u8, u8)> {
        let slots = self.slots.iter().zip(POOL);
        slots.filter(|(s, _)| s.dirty || !dirty_only).filter_map(|(s, host)| Some((s.guest?, host))).collect()
    }

    /// Writes changed registers back. The cached copies stay valid.
    fn flush(&mut self) {
        for (guest, host) in self.cached(true) {
            self.a.store(RBX, x(guest), host);
        }
        for slot in &mut self.slots {
            slot.dirty = false;
        }
    }

    // Leaving the block.

    fn set_pc(&mut self, pc: u64) {
        self.a.mov_imm(RAX, pc);
        self.a.store(RBX, PC, RAX);
    }

    fn leave_block(&mut self) {
        self.a.mov_imm(RAX, 0);
        self.a.jump_to(self.leave);
    }

    fn exit_to(&mut self, pc: u64, code: Option<u64>) {
        if let Some(code) = code {
            self.a.jump_to(code);
            return;
        }
        // The dispatcher patches this jump, which first goes to the code just after it.
        let site = self.a.here();
        let jump = self.a.jump();
        self.a.land(jump);
        self.set_pc(pc);
        self.a.mov_imm(RAX, site);
        self.a.jump_to(self.leave);
    }

    fn branch(&mut self, cond: Option<u8>, taken: u64, next: u64, resolve: impl Fn(u64) -> Option<u64>) {
        if let Some(cond) = cond {
            let skip = self.a.jump_if(cond ^ 1);
            self.exit_to(taken, resolve(taken));
            self.a.land(skip);
            self.exit_to(next, resolve(next));
        } else {
            self.exit_to(taken, resolve(taken));
        }
    }

    /// Jumps to the guest address in RAX.
    fn exit_indirect(&mut self, jump_cache: u64) {
        const _: () = assert!(size_of::<JumpEntry>() == 16 && offset_of!(JumpEntry, code) == 8);
        self.a.mov(true, RCX, RAX);
        self.a.shift_imm(false, 5, RCX, 2);
        self.a.alu_imm(false, Alu::And, RCX, JUMP_CACHE_LEN as i32 - 1);
        self.a.shift_imm(false, 4, RCX, 4);
        self.a.mov_imm(RDX, jump_cache);
        self.a.rx(true, &[0x3b], RAX, (RDX, RCX, 0, 0));
        let miss = self.a.jump_if(cc::NE);
        self.a.rx(false, &[0xff], 4, (RDX, RCX, 0, 8));
        self.a.land(miss);
        self.a.store(RBX, PC, RAX);
        self.leave_block();
    }

    // The interpreter.

    fn call_interpreter(&mut self, word: u32, pc: u64) {
        self.a.mov(true, RDI, RBX);
        self.a.load(RSI, RSP, 0);
        self.a.mov_imm(RDX, word as u64);
        self.a.mov_imm(RCX, pc);
        self.a.mov_imm(RAX, interpret as *const () as u64);
        self.a.rr(false, &[0xff], 2, RAX);
    }

    fn fallback(&mut self, word: u32, pc: u64) {
        self.flush();
        self.call_interpreter(word, pc);
        self.a.test(false, RAX, RAX);
        let ok = self.a.jump_if(cc::E);
        self.leave_block();
        self.a.land(ok);
        self.slots = Default::default();
        self.flags = HostFlags::Unknown;
    }

    /// Sends `jumps` to the interpreter, which runs the instruction and comes back here.
    pub(super) fn cold_path(&mut self, jumps: Vec<Jump>, word: u32, pc: u64) {
        let save = self.cached(true);
        self.cold_path_saving(jumps, save, word, pc);
    }

    /// The same, with the registers that were not written back yet when the jumps happened.
    pub(super) fn cold_path_saving(&mut self, jumps: Vec<Jump>, save: Vec<(u8, u8)>, word: u32, pc: u64) {
        if !jumps.is_empty() {
            let (resume, reload) = (self.a.here(), self.cached(false));
            self.cold.push(Cold { jumps, sites: Vec::new(), save, reload, word, pc, resume });
        }
    }

    fn emit_cold(&mut self) {
        for cold in std::mem::take(&mut self.cold) {
            for jump in cold.jumps {
                self.a.land(jump);
            }
            let here = self.a.here();
            self.sites.extend(cold.sites.into_iter().map(|site| (site, here)));
            for (guest, host) in cold.save {
                self.a.store(RBX, x(guest), host);
            }
            self.call_interpreter(cold.word, cold.pc);
            self.a.test(false, RAX, RAX);
            let ok = self.a.jump_if(cc::E);
            self.leave_block();
            self.a.land(ok);
            for (guest, host) in cold.reload {
                self.a.load(host, RBX, x(guest));
            }
            self.a.jump_to(cold.resume);
        }
    }

    // Flags.

    fn save_flags(&mut self, kind: HostFlags, live: bool) {
        if live {
            let carry = if kind == HostFlags::Sub { cc::AE } else { cc::B };
            for (cond, at) in [(cc::S, FLAG_N), (cc::E, FLAG_Z), (carry, FLAG_C), (cc::O, FLAG_V)] {
                self.a.rm(false, &[0x0f, 0x90 | cond], 0, RBX, at);
            }
        }
        self.flags = kind;
    }

    /// The host condition matching a guest one, or `None` for always. May use RDX.
    pub(super) fn condition(&mut self, cond: u8) -> Option<u8> {
        let kind = self.flags;
        let host = match (cond >> 1, kind) {
            (7, _) => return None,
            (0, HostFlags::Add | HostFlags::Sub) => cc::E,
            (1, HostFlags::Add) => cc::B,
            (1, HostFlags::Sub) => cc::AE,
            (2, HostFlags::Add | HostFlags::Sub) => cc::S,
            (3, HostFlags::Add | HostFlags::Sub) => cc::O,
            (4, HostFlags::Sub) => cc::A,
            (5, HostFlags::Add | HostFlags::Sub) => cc::GE,
            (6, HostFlags::Add | HostFlags::Sub) => cc::G,
            (group, _) => {
                self.flags = HostFlags::Unknown;
                self.condition_from_memory(group)
            }
        };
        Some(host ^ (cond & 1))
    }

    fn condition_from_memory(&mut self, group: u8) -> u8 {
        const XOR: &[u8] = &[0x32];
        const OR: &[u8] = &[0x0a];
        const CMP: &[u8] = &[0x3a];
        const LOAD: &[u8] = &[0x0f, 0xb6];
        let (first, rest, cond): (i32, &[(&[u8], i32)], u8) = match group {
            0 => (FLAG_Z, &[], cc::NE),
            1 => (FLAG_C, &[], cc::NE),
            2 => (FLAG_N, &[], cc::NE),
            3 => (FLAG_V, &[], cc::NE),
            4 => (FLAG_C, &[(CMP, FLAG_Z)], cc::A),
            5 => (FLAG_N, &[(CMP, FLAG_V)], cc::E),
            _ => (FLAG_N, &[(XOR, FLAG_V), (OR, FLAG_Z)], cc::E),
        };
        self.a.rm(false, LOAD, RDX, RBX, first);
        for &(op, at) in rest {
            self.a.rm(false, op, RDX, RBX, at);
        }
        if rest.is_empty() {
            self.a.test(false, RDX, RDX);
        }
        cond
    }

    // Instructions.

    fn operand(&mut self, dst: u8, wide: bool, op: Operand) {
        match op {
            Operand::Imm(v) => self.a.mov_imm(dst, v),
            Operand::Shifted { rm, shift, amount } => {
                self.get(dst, rm, false);
                if amount != 0 {
                    self.a.shift_imm(wide, shift_digit(shift), dst, amount);
                }
            }
            Operand::Extended { rm, option, amount } => {
                self.get(dst, rm, false);
                self.extend(dst, option, amount);
            }
        }
    }

    fn extend(&mut self, reg: u8, option: u8, amount: u8) {
        match option {
            0 => self.a.rr(false, &[0x0f, 0xb6], reg, reg),
            1 => self.a.rr(false, &[0x0f, 0xb7], reg, reg),
            2 => self.a.mov(false, reg, reg),
            4 => self.a.rr(true, &[0x0f, 0xbe], reg, reg),
            5 => self.a.rr(true, &[0x0f, 0xbf], reg, reg),
            6 => self.a.rr(true, &[0x63], reg, reg),
            _ => {}
        }
        self.a.shift_imm(true, 4, reg, amount);
    }

    /// Applies `op` between RAX and an operand. Uses RCX.
    fn arithmetic(&mut self, wide: bool, alu: Alu, op: Operand, invert: bool) {
        match op {
            Operand::Imm(v) if !wide || v as i64 == v as i32 as i64 => self.a.alu_imm(wide, alu, RAX, v as i32),
            Operand::Shifted { rm, amount: 0, .. } if rm != 31 && !invert => {
                let src = self.host(rm, true);
                self.a.alu(wide, alu, RAX, src);
            }
            _ => {
                self.operand(RCX, wide, op);
                if invert {
                    self.a.not(RCX);
                }
                self.a.alu(wide, alu, RAX, RCX);
            }
        }
    }

    /// Instructions without memory access. `false` if there is no fast path.
    fn simple(&mut self, inst: &Inst, pc: u64, live: bool) -> bool {
        let before = self.flags;
        // Most of what follows changes the host flags. The cases that do not put this back.
        self.flags = HostFlags::Unknown;
        match *inst {
            Inst::Nop => self.flags = before,
            Inst::Adr { page, rd, offset } => {
                let base = if page { pc & !0xfff } else { pc };
                self.set_const(rd, base.wrapping_add(offset as u64));
                self.flags = before;
            }
            Inst::AddSub { wide, sub, set, sp, rd, rn, op } => {
                if let (false, Operand::Imm(v)) = (set, op) {
                    if v <= i32::MAX as u64 && rd != 31 && rn != 31 {
                        // lea, which leaves the host flags alone.
                        let src = self.host(rn, true);
                        let dst = self.host(rd, false);
                        let v = if sub { -(v as i32) } else { v as i32 };
                        self.a.rm(wide, &[0x8d], dst, src, v);
                        self.mark_dirty(rd);
                        self.flags = before;
                        return true;
                    }
                }
                self.get(RAX, rn, sp);
                self.arithmetic(wide, if sub { Alu::Sub } else { Alu::Add }, op, false);
                if set {
                    self.save_flags(if sub { HostFlags::Sub } else { HostFlags::Add }, live);
                }
                self.set(rd, RAX, sp && !set);
            }
            Inst::AddSubCarry { wide, sub, set, rd, rn, rm } => {
                self.get(RAX, rn, false);
                self.get(RCX, rm, false);
                if sub {
                    self.a.not(RCX);
                }
                // Adding 0xff to the stored carry moves it to the host carry.
                self.a.rm(false, &[0x0f, 0xb6], RDX, RBX, FLAG_C);
                self.a.rr(false, &[0x80], 0, RDX);
                self.a.byte(0xff);
                self.a.alu(wide, Alu::Adc, RAX, RCX);
                if set {
                    self.save_flags(HostFlags::Add, live);
                }
                self.set(rd, RAX, false);
            }
            Inst::Logic { wide, kind, invert, set, rd, rn, op } => {
                let to_sp = matches!(op, Operand::Imm(_)) && !set;
                if kind == Logic::Orr && rn == 31 {
                    self.operand(RAX, wide, op);
                    if invert {
                        self.a.not(RAX);
                    }
                    if !wide {
                        self.a.mov(false, RAX, RAX);
                    }
                } else {
                    self.get(RAX, rn, false);
                    let alu = match kind {
                        Logic::And => Alu::And,
                        Logic::Orr => Alu::Or,
                        Logic::Eor => Alu::Xor,
                    };
                    self.arithmetic(wide, alu, op, invert);
                }
                if set {
                    // The host clears carry and overflow, as the guest does.
                    self.save_flags(HostFlags::Add, live);
                }
                self.set(rd, RAX, to_sp);
            }
            Inst::MoveWide { wide, kind, rd, imm, shift } => {
                let value = (imm as u64) << shift;
                let mask = if wide { u64::MAX } else { u32::MAX as u64 };
                match kind {
                    Wide::Zero | Wide::Neg => {
                        self.set_const(rd, if kind == Wide::Neg { !value & mask } else { value });
                        self.flags = before;
                    }
                    Wide::Keep => {
                        self.get(RAX, rd, false);
                        self.a.mov_imm(RCX, !(0xffff << shift) & mask);
                        self.a.alu(true, Alu::And, RAX, RCX);
                        self.a.mov_imm(RCX, value);
                        self.a.alu(true, Alu::Or, RAX, RCX);
                        self.set(rd, RAX, false);
                    }
                }
            }
            Inst::Bitfield { wide, kind, rd, rn, immr, imms } => {
                let bits = if wide { 64 } else { 32 };
                self.get(RAX, rn, false);
                // Shift the field to the top, then down to its place.
                let up = bits - 1 - imms;
                let at = if imms >= immr { 0 } else { bits - immr };
                self.a.shift_imm(wide, 4, RAX, up);
                let digit = if kind == Field::Signed { 7 } else { 5 };
                let width = if imms >= immr { imms - immr + 1 } else { imms + 1 };
                self.a.shift_imm(wide, digit, RAX, bits - width - at);
                if kind == Field::Insert {
                    let mask = !((u64::MAX >> (64 - width)) << at);
                    self.get(RCX, rd, false);
                    self.a.mov_imm(RDX, if wide { mask } else { mask as u32 as u64 });
                    self.a.alu(true, Alu::And, RCX, RDX);
                    self.a.alu(true, Alu::Or, RAX, RCX);
                }
                self.set(rd, RAX, false);
            }
            Inst::Extract { wide, rd, rn, rm, lsb } => {
                self.get(RAX, rm, false);
                self.get(RCX, rn, false);
                if lsb == 0 {
                    self.a.shift_imm(wide, 5, RAX, 0);
                } else {
                    self.a.rr(wide, &[0x0f, 0xac], RCX, RAX);
                    self.a.byte(lsb);
                }
                self.set(rd, RAX, false);
            }
            Inst::CondCompare { wide, sub, rn, op, nzcv, cond } => {
                self.get(RAX, rn, false);
                self.operand(RCX, wide, op);
                self.flags = before;
                let skip = self.condition(cond).map(|cond| self.a.jump_if(cond ^ 1));
                self.a.alu(wide, if sub { Alu::Sub } else { Alu::Add }, RAX, RCX);
                self.save_flags(if sub { HostFlags::Sub } else { HostFlags::Add }, true);
                if let Some(skip) = skip {
                    let done = self.a.jump();
                    self.a.land(skip);
                    for (at, bit) in [(FLAG_N, 3), (FLAG_Z, 2), (FLAG_C, 1), (FLAG_V, 0)] {
                        self.a.rm(false, &[0xc6], 0, RBX, at);
                        self.a.byte(nzcv >> bit & 1);
                    }
                    self.a.land(done);
                    self.flags = HostFlags::Unknown;
                }
            }
            Inst::CondSelect { wide, invert, increment, rd, rn, rm, cond } => {
                self.get(RAX, rm, false);
                self.get(RCX, rn, false);
                if invert {
                    self.a.not(RAX);
                }
                if increment {
                    // lea rax, [rax + 1] keeps the flags.
                    self.a.rm(true, &[0x8d], RAX, RAX, 1);
                }
                self.flags = before;
                match self.condition(cond) {
                    Some(cond) => self.a.rr(wide, &[0x0f, 0x40 | cond], RAX, RCX),
                    None => self.a.mov(wide, RAX, RCX),
                }
                self.set(rd, RAX, false);
            }
            Inst::Unary { wide, op, rd, rn } => {
                match (op, wide) {
                    (Unary::Rev64, _) | (Unary::Rev32, false) => {
                        self.get(RAX, rn, false);
                        self.a.rr(wide, &[0x0f], 1, RAX);
                    }
                    (Unary::Clz, _) => {
                        let bits = if wide { 64 } else { 32 };
                        self.get(RCX, rn, false);
                        self.a.rr(wide, &[0x0f, 0xbd], RAX, RCX);
                        // BSR leaves its result undefined for zero.
                        self.a.mov_imm(RCX, bits * 2 - 1);
                        self.a.rr(wide, &[0x0f, 0x40 | cc::E], RAX, RCX);
                        self.a.alu_imm(false, Alu::Xor, RAX, bits as i32 - 1);
                    }
                    _ => return false,
                }
                self.set(rd, RAX, false);
            }
            Inst::Binary { wide, op, rd, rn, rm } => {
                match op {
                    Binary::Shift(kind) => {
                        self.get(RAX, rn, false);
                        self.get(RCX, rm, false);
                        self.a.rr(wide, &[0xd3], shift_digit(kind), RAX);
                        if !wide {
                            self.a.mov(false, RAX, RAX);
                        }
                    }
                    Binary::Udiv | Binary::Sdiv => self.divide(wide, op == Binary::Sdiv, rn, rm),
                    Binary::Crc32 { .. } => return false,
                }
                self.set(rd, RAX, false);
            }
            Inst::MulAdd { wide, sub, rd, rn, rm, ra } => {
                self.get(RAX, rn, false);
                self.get(RCX, rm, false);
                self.multiply_add(wide, sub, rd, ra);
            }
            Inst::MulAddLong { signed, sub, rd, rn, rm, ra } => {
                self.get(RAX, rn, false);
                self.get(RCX, rm, false);
                let option = if signed { 6 } else { 2 };
                self.extend(RAX, option, 0);
                self.extend(RCX, option, 0);
                self.multiply_add(true, sub, rd, ra);
            }
            Inst::MulHigh { signed, rd, rn, rm } => {
                self.get(RAX, rn, false);
                self.get(RCX, rm, false);
                self.a.rr(true, &[0xf7], if signed { 5 } else { 4 }, RCX);
                self.set(rd, RDX, false);
            }
            _ => return false,
        }
        true
    }

    /// `rd` = `ra` plus or minus RAX * RCX.
    fn multiply_add(&mut self, wide: bool, sub: bool, rd: u8, ra: u8) {
        self.a.rr(wide, &[0x0f, 0xaf], RAX, RCX);
        self.get(RCX, ra, false);
        self.a.alu(wide, if sub { Alu::Sub } else { Alu::Add }, RCX, RAX);
        self.set(rd, RCX, false);
    }

    /// RAX = `rn` / `rm`, with the guest's results for the cases the host traps on.
    fn divide(&mut self, wide: bool, signed: bool, rn: u8, rm: u8) {
        self.get(RAX, rn, false);
        self.get(RCX, rm, false);
        self.a.test(wide, RCX, RCX);
        let zero = self.a.jump_if(cc::E);
        let mut done = Vec::new();
        if signed {
            self.a.alu_imm(wide, Alu::Cmp, RCX, -1);
            let normal = self.a.jump_if(cc::NE);
            self.a.rr(wide, &[0xf7], 3, RAX);
            done.push(self.a.jump());
            self.a.land(normal);
            // cdq or cqo
            self.a.code.extend_from_slice(&[0x40 | (wide as u8) << 3, 0x99]);
            self.a.rr(wide, &[0xf7], 7, RCX);
        } else {
            self.a.mov_imm(RDX, 0);
            self.a.rr(wide, &[0xf7], 6, RCX);
        }
        done.push(self.a.jump());
        self.a.land(zero);
        self.a.mov_imm(RAX, 0);
        for jump in done {
            self.a.land(jump);
        }
    }

    /// Loads and stores. `false` if there is no fast path.
    fn memory(&mut self, inst: &Inst, word: u32, pc: u64) -> bool {
        let (size, regs, load, kind, rn, addr) = match *inst {
            Inst::Load { size, kind, rt, rn, addr } => (size, [Some(rt), None], true, kind, rn, addr),
            Inst::LoadPair { size, kind, rt, rt2, rn, addr } => (size, [Some(rt), Some(rt2)], true, kind, rn, addr),
            Inst::Store { size, vector, rt, rn, addr } => {
                (size, [Some(rt), None], false, if vector { Kind::Vector } else { Kind::Int }, rn, addr)
            }
            Inst::StorePair { size, vector, rt, rt2, rn, addr } => {
                (size, [Some(rt), Some(rt2)], false, if vector { Kind::Vector } else { Kind::Int }, rn, addr)
            }
            _ => return false,
        };
        let regs: Vec<u8> = regs.into_iter().flatten().collect();
        let vector = kind == Kind::Vector;
        let writeback = match addr {
            Addr::Pre(o) | Addr::Post(o) => Some(o as i32),
            _ => None,
        };
        if writeback.is_some() && load && !vector && regs.contains(&rn) {
            return false;
        }

        // All register allocation comes before the first jump, so that both paths agree on it.
        let base = self.host(rn, true);
        let index = match addr {
            Addr::Register { rm, .. } if rm != 31 => Some(self.host(rm, true)),
            _ => None,
        };
        let hosts: Vec<Option<u8>> =
            regs.iter().map(|&r| (!vector && r != 31).then(|| self.host(r, !load))).collect();
        self.a.mov(true, RAX, base);
        match addr {
            Addr::Offset(o) | Addr::Pre(o) if o != 0 => self.a.alu_imm(true, Alu::Add, RAX, o as i32),
            Addr::Register { option, amount, .. } => {
                if let Some(index) = index {
                    self.a.mov(true, RCX, index);
                    self.extend(RCX, option, amount);
                    self.a.alu(true, Alu::Add, RAX, RCX);
                }
            }
            _ => {}
        }

        let (at, jumps) = if self.direct {
            self.window_address(regs.len() == 2 && !load, regs.len() as i32 * (1 << size))
        } else {
            self.walk(load, regs.len() as i32 * (1 << size))
        };
        let at = |i: usize| (at.0, at.1, 0, (i as i8) << size);

        // A fault may only happen before anything changes, as the slow path starts over.
        let save = self.cached(true);
        let mut sites = Vec::new();
        if load {
            const SCRATCH: [u8; 2] = [RAX, RCX];
            let pair = regs.len() == 2;
            for (i, host) in hosts.iter().enumerate() {
                sites.push(self.a.here());
                if vector && size == 4 {
                    self.a.rx(false, &[0x0f, 0x10], i as u8, at(i));
                } else {
                    // Loads to the zero register still have to touch memory, as they can fault.
                    let dst = if pair { SCRATCH[i] } else { host.unwrap_or(RAX) };
                    // The address of a page table walk is in RCX, which the second load may replace.
                    self.load_int(size, kind, dst, at(i));
                }
            }
            for (i, (&guest, &host)) in regs.iter().zip(&hosts).enumerate() {
                if vector && size == 4 {
                    self.a.rm(false, &[0x0f, 0x11], i as u8, RBX, v(guest));
                } else if vector {
                    self.a.store(RBX, v(guest), SCRATCH[i]);
                    self.a.mov_imm(RDX, 0);
                    self.a.store(RBX, v(guest) + 8, RDX);
                } else if let Some(host) = host {
                    if pair {
                        self.a.mov(true, host, SCRATCH[i]);
                    }
                    self.mark_dirty(guest);
                }
            }
        } else {
            for (i, (&guest, &host)) in regs.iter().zip(&hosts).enumerate() {
                if vector && size == 4 {
                    self.a.rm(false, &[0x0f, 0x10], 0, RBX, v(guest));
                    sites.push(self.a.here());
                    self.a.rx(false, &[0x0f, 0x11], 0, at(i));
                    continue;
                }
                if vector {
                    self.a.load(RAX, RBX, v(guest));
                } else if host.is_none() {
                    self.a.mov_imm(RAX, 0);
                }
                sites.push(self.a.here());
                self.store_int(size, host.unwrap_or(RAX), at(i));
            }
        }
        if !self.direct {
            sites.clear();
        }
        if let Some(offset) = writeback {
            self.a.alu_imm(true, Alu::Add, base, offset);
            self.mark_dirty(rn);
        }
        let (resume, reload) = (self.a.here(), self.cached(false));
        self.cold.push(Cold { jumps, sites, save, reload, word, pc, resume });
        self.flags = HostFlags::Unknown;
        true
    }

    /// Turns the guest address in RAX into the registers of a host one, for the window. Uses RCX.
    /// With `whole`, accesses to two pages take the slow path, as the second may fault after the first was written.
    fn window_address(&mut self, whole: bool, bytes: i32) -> ((u8, u8), Vec<Jump>) {
        let mut jumps = Vec::new();
        self.a.mov(true, RDX, RAX);
        if whole {
            self.a.mov(false, RCX, RAX);
            self.a.alu_imm(false, Alu::And, RCX, PAGE_SIZE as i32 - 1);
            self.a.alu_imm(false, Alu::Cmp, RCX, PAGE_SIZE as i32 - bytes);
            jumps.push(self.a.jump_if(cc::A));
        }
        self.a.shift_imm(true, 5, RAX, ADDR_BITS as u8);
        jumps.push(self.a.jump_if(cc::NE));
        ((R12, RDX), jumps)
    }

    /// The same with the page tables, for hosts without a window.
    fn walk(&mut self, load: bool, bytes: i32) -> ((u8, u8), Vec<Jump>) {
        let mut jumps = Vec::new();
        self.a.mov(false, RCX, RAX);
        self.a.alu_imm(false, Alu::And, RCX, PAGE_SIZE as i32 - 1);
        if bytes > 1 {
            self.a.alu_imm(false, Alu::Cmp, RCX, PAGE_SIZE as i32 - bytes);
            jumps.push(self.a.jump_if(cc::A));
        }
        self.a.mov(true, RDX, RAX);
        self.a.shift_imm(true, 5, RDX, (PAGE_BITS + L2_BITS) as u8);
        self.a.alu_imm(true, Alu::Cmp, RDX, 1 << (ADDR_BITS - PAGE_BITS - L2_BITS));
        jumps.push(self.a.jump_if(cc::AE));
        self.a.rx(true, &[0x8b], RDX, (if load { R12 } else { R13 }, RDX, 3, 0));
        self.a.shift_imm(true, 5, RAX, PAGE_BITS as u8);
        self.a.alu_imm(false, Alu::And, RAX, (1 << L2_BITS) - 1);
        self.a.rx(true, &[0x8b], RDX, (RDX, RAX, 3, 0));
        self.a.test(true, RDX, RDX);
        jumps.push(self.a.jump_if(cc::E));
        ((RDX, RCX), jumps)
    }

    fn load_int(&mut self, size: u8, kind: Kind, dst: u8, at: (u8, u8, u8, i8)) {
        let (wide, op): (bool, &[u8]) = match (kind, size) {
            (Kind::Signed { to64 }, 0) => (to64, &[0x0f, 0xbe]),
            (Kind::Signed { to64 }, 1) => (to64, &[0x0f, 0xbf]),
            (Kind::Signed { .. }, _) => (true, &[0x63]),
            (_, 0) => (false, &[0x0f, 0xb6]),
            (_, 1) => (false, &[0x0f, 0xb7]),
            (_, 2) => (false, &[0x8b]),
            _ => (true, &[0x8b]),
        };
        self.a.rx(wide, op, dst, at);
    }

    fn store_int(&mut self, size: u8, src: u8, at: (u8, u8, u8, i8)) {
        if size == 1 {
            self.a.byte(0x66);
        }
        self.a.rx(size == 3, if size == 0 { &[0x88] } else { &[0x89] }, src, at);
    }
}
