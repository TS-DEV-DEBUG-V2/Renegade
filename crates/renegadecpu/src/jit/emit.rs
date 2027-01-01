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

use std::mem::offset_of;

use super::asm::{cc, Alu, Asm, Jump, R12, R13, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use super::vector::{scalar, Features};
use super::small::Source;
use super::{Blocks, Common, JumpEntry, SlowPath, JUMP_CACHE_LEN, NO_GUEST};
use crate::host::GUARD;
use crate::decode::{Addr, Binary, Field, Inst, Kind, Logic, Operand, Shift, Unary, Wide};
use crate::mem::{Memory, ADDR_BITS, L2_BITS, PAGE_BITS, PAGE_SIZE};
use super::loops::{self, Pause, Used};
use crate::interp::{NZCV, TPIDR, TPIDRRO};
use crate::{Cpu, Exclusive, Flags};

const MAX_BLOCK: usize = 64;
/// Host registers that hold guest registers.
pub(super) const POOL: [u8; 9] = [RBP, RSI, RDI, 8, 9, 10, 11, 14, 15];

pub(super) const SPILL: i32 = offset_of!(Cpu, spill) as i32;
pub(super) const JUMP_CACHE: i32 = offset_of!(Cpu, jump_cache) as i32;
const PC: i32 = offset_of!(Cpu, pc) as i32;
pub(super) const BUDGET: i32 = offset_of!(Cpu, budget) as i32;
const FPCR: i32 = offset_of!(Cpu, fpcr) as i32;
pub(super) const FLAG_N: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, n)) as i32;
pub(super) const FLAG_Z: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, z)) as i32;
pub(super) const FLAG_C: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, c)) as i32;
pub(super) const FLAG_V: i32 = (offset_of!(Cpu, flags) + offset_of!(Flags, v)) as i32;

pub(super) const EXCLUSIVE_AT: i32 = (offset_of!(Cpu, exclusive) + offset_of!(Exclusive, at)) as i32;
pub(super) const EXCLUSIVE_BYTES: i32 = (offset_of!(Cpu, exclusive) + offset_of!(Exclusive, bytes)) as i32;
pub(super) const EXCLUSIVE_VALUE: i32 = (offset_of!(Cpu, exclusive) + offset_of!(Exclusive, value)) as i32;

fn x(guest: u8) -> i32 {
    offset_of!(Cpu, x) as i32 + guest as i32 * 8
}

pub(super) fn v(guest: u8) -> i32 {
    offset_of!(Cpu, v) as i32 + guest as i32 * 16
}

/// An instruction of a block, and where it is.
#[derive(Clone, Copy)]
pub struct Step {
    pub pc: u64,
    pub word: u32,
    pub(super) inst: Inst,
    /// For branches: whether the block goes on with the next step, and leaves only if the guest goes elsewhere.
    follow: bool,
}

/// The instructions of the block at `pc`. Empty if the first one is not readable.
///
/// A block follows jumps, calls and their returns, and conditional branches that go forward, as if not taken.
/// It ends at branches that go back, which are loops, and wherever the next instruction is not known.
pub fn fetch(mem: &Memory, pc: u64, is_32: bool) -> Vec<Step> {
    let mut source = Source::new(mem, is_32);
    let mut steps: Vec<Step> = Vec::with_capacity(MAX_BLOCK);
    let mut returns = Vec::new();
    let mut here = pc;
    while steps.len() < MAX_BLOCK {
        let Some((inst, word)) = source.at(here) else { break };
        let next = here.wrapping_add(4);
        let onward = match inst {
            Inst::Branch { link, offset } => {
                let target = here.wrapping_add(offset as u64);
                let is_known = target == pc || steps.iter().any(|s| s.pc == target);
                if link && !is_known {
                    returns.push(next);
                }
                (!is_known).then_some(target)
            }
            Inst::BranchCond { offset, .. } | Inst::BranchZero { offset, .. } | Inst::BranchBit { offset, .. } => {
                (offset > 0).then_some(next)
            }
            Inst::BranchReg { link: false, rn: 30 } => returns.pop(),
            // Whether floating point follows the usual rules is only looked at when a block starts.
            Inst::WriteSystem { reg, .. } if reg != NZCV => None,
            Inst::BranchReg { .. } | Inst::Svc(_) | Inst::Brk(_) | Inst::Undefined(_) => None,
            _ => Some(next),
        };
        steps.push(Step { pc: here, word, inst, follow: is_branch(&inst) && onward.is_some() });
        let Some(onward) = onward else { break };
        here = onward;
    }
    if let Some(last) = steps.last_mut() {
        last.follow = false;
    }
    steps
}

fn is_branch(inst: &Inst) -> bool {
    use Inst::*;
    matches!(inst, Branch { .. } | BranchCond { .. } | BranchZero { .. } | BranchBit { .. } | BranchReg { .. })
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

/// The guest register in each host register, or `NO_GUEST`.
pub(super) type Cached = [u8; POOL.len()];

/// A finished block. The accesses that may fault come with the addresses of their slow paths.
pub(super) struct Code {
    pub code: Vec<u8>,
    pub sites: Vec<(u64, u64)>,
    pub slow_paths: Vec<SlowPath>,
}

/// A slow path, placed after the block so that the usual case falls through.
pub(super) struct Cold {
    pub(super) jumps: Vec<Jump>,
    /// Accesses that come here if they fault.
    pub(super) sites: Vec<u64>,
    pub(super) save: Cached,
    pub(super) reload: Cached,
    pub(super) word: u32,
    pub(super) pc: u64,
    pub(super) resume: u64,
    /// Vector registers that are expected in the host's.
    pub(super) warm: super::warm::Places,
}

/// Where a block is left in the middle, placed after it like slow paths.
struct SideExit {
    jump: Jump,
    save: Cached,
    /// Instructions of the block that did not run.
    rest: i32,
    /// Flags that the host still holds and the target may read.
    flags: HostFlags,
    /// `None` for the address in RAX.
    target: Option<(u64, Option<u64>)>,
}

pub(super) struct Block {
    pub(super) a: Asm,
    slots: [Slot; POOL.len()],
    pub(super) warm: super::warm::Warm,
    /// Number of the current instruction, from 1. Registers it uses are not evicted.
    pub(super) now: usize,
    used: Used,
    pub(super) pauses: Vec<Pause>,
    pub(super) flags: HostFlags,
    /// Whether the guest's flags in memory are the same as those of the host.
    flags_saved: bool,
    pub(super) features: Features,
    /// How far each guest register can be outside of the guest's addresses. `UNCHECKED` if nothing is known.
    pub(super) near: [i32; 32],
    pub(super) common: Common,
    pub(super) sites: Vec<(u64, u64)>,
    slow_paths: Vec<SlowPath>,
    pub(super) cold: Vec<Cold>,
    side_exits: Vec<SideExit>,
}

const UNCHECKED: i32 = i32::MAX;

/// Compiles the block at `pc` for the host address `at`.
pub(super) fn block(
    steps: &[Step],
    pc: u64,
    at: u64,
    common: Common,
    blocks: &Blocks,
    flags_wanted: &dyn Fn(u64) -> bool,
) -> Code {
    let (code, used) = pass(steps, pc, at, common, blocks, flags_wanted, None);
    if loops::is_loop(steps, pc) && !used.forgets {
        // Again, now that it is known which registers the rounds share.
        return pass(steps, pc, at, common, blocks, flags_wanted, Some(used)).0;
    }
    code
}

fn pass(
    steps: &[Step],
    pc: u64,
    at: u64,
    common: Common,
    blocks: &Blocks,
    flags_wanted: &dyn Fn(u64) -> bool,
    known: Option<Used>,
) -> (Code, Used) {
    let mut b = Block {
        a: Asm::new(at),
        slots: Default::default(),
        warm: Default::default(),
        now: 0,
        used: Used::default(),
        pauses: Vec::new(),
        flags: HostFlags::Unknown,
        flags_saved: true,
        features: common.features,
        near: [UNCHECKED; 32],
        common,
        sites: Vec::with_capacity(MAX_BLOCK),
        slow_paths: Vec::with_capacity(MAX_BLOCK),
        cold: Vec::with_capacity(MAX_BLOCK),
        side_exits: Vec::with_capacity(16),
    };
    let count = steps.len() as i32;

    #[cfg(feature = "profile")]
    {
        b.a.mov_imm(RAX, super::profile::counter(pc, &steps.iter().map(|s| s.word).collect::<Vec<_>>()));
        b.a.alu_mem_imm(Alu::Add, RAX, 0, 1);
    }
    b.a.alu_mem_imm(Alu::Sub, RBX, BUDGET, count);
    let out_of_budget = b.a.jump_if(cc::S);
    let unusual_floats = steps.iter().any(|s| matches!(s.inst, Inst::Float(_))).then(|| {
        b.a.rm(false, &[0xf7], 0, RBX, FPCR);
        (!super::modes::FAST).to_le_bytes().into_iter().for_each(|byte| b.a.byte(byte));
        b.a.jump_if(cc::NE)
    });

    let head = known.and_then(|used| b.start_loop(used));
    // Registers that the first instruction does not use can be replaced.
    let first = b.now;
    let resolve = |target: u64| if target == pc { Some(at) } else { blocks.get(&target).copied() };
    let mut ended = false;
    for (i, step) in steps.iter().enumerate() {
        let Step { pc: here, word, ref inst, follow } = *step;
        let next = here.wrapping_add(4);
        let rest = count - i as i32 - 1;
        b.now = first + i + 1;
        match *inst {
            Inst::Branch { link, .. } if follow => {
                if link {
                    b.set_const(30, next);
                }
                continue;
            }
            Inst::BranchCond { cond, offset } if follow => {
                let target = here.wrapping_add(offset as u64);
                let jump = match b.condition(cond) {
                    Some(cond) => b.a.jump_if(cond),
                    None => b.a.jump(),
                };
                let flags = if !b.flags_saved && flags_wanted(target) { b.flags } else { HostFlags::Unknown };
                b.side_exit(jump, rest, flags, Some((target, resolve(target))));
                continue;
            }
            Inst::BranchZero { wide, nonzero, rt, offset } if follow => {
                let target = here.wrapping_add(offset as u64);
                if rt == 31 {
                    b.a.mov_imm(RAX, 0);
                }
                let reg = if rt == 31 { RAX } else { b.host(rt, true) };
                b.a.test(wide, reg, reg);
                b.flags = HostFlags::Unknown;
                let jump = b.a.jump_if(if nonzero { cc::NE } else { cc::E });
                b.side_exit(jump, rest, HostFlags::Unknown, Some((target, resolve(target))));
                continue;
            }
            Inst::BranchBit { nonzero, bit, rt, offset } if follow => {
                let target = here.wrapping_add(offset as u64);
                if rt == 31 {
                    b.a.mov_imm(RAX, 0);
                }
                let reg = if rt == 31 { RAX } else { b.host(rt, true) };
                b.a.rr(true, &[0x0f, 0xba], 4, reg);
                b.a.byte(bit);
                b.flags = HostFlags::Unknown;
                let jump = b.a.jump_if(if nonzero { cc::B } else { cc::AE });
                b.side_exit(jump, rest, HostFlags::Unknown, Some((target, resolve(target))));
                continue;
            }
            Inst::BranchReg { rn, .. } if follow => {
                // A return to the call that is in this block, unless the guest changed its mind.
                b.get(RAX, rn, false);
                b.a.mov_imm(RCX, steps[i + 1].pc);
                b.a.alu(true, Alu::Cmp, RAX, RCX);
                b.flags = HostFlags::Unknown;
                let jump = b.a.jump_if(cc::NE);
                b.side_exit(jump, rest, HostFlags::Unknown, None);
                continue;
            }
            Inst::Branch { link, offset } => {
                if link {
                    b.set_const(30, next);
                }
                let target = here.wrapping_add(offset as u64);
                if target != pc || b.next_round(head, None, count).is_none() {
                    b.flush();
                    b.exit_to(target, resolve(target));
                }
            }
            Inst::BranchCond { cond, offset } => {
                let cond = b.condition(cond);
                if here.wrapping_add(offset as u64) == pc {
                    if let Some(done) = b.next_round(head, cond, count) {
                        b.end_loop(done, next, resolve(next));
                        ended = true;
                        continue;
                    }
                }
                // Only moves, which keep the flags.
                b.flush();
                b.branch(cond, here.wrapping_add(offset as u64), next, resolve);
            }
            Inst::BranchZero { wide, nonzero, rt, offset } => {
                b.get(RAX, rt, false);
                b.a.test(wide, RAX, RAX);
                let cond = if nonzero { cc::NE } else { cc::E };
                if here.wrapping_add(offset as u64) == pc {
                    if let Some(done) = b.next_round(head, Some(cond), count) {
                        b.end_loop(done, next, resolve(next));
                        ended = true;
                        continue;
                    }
                }
                b.flush();
                b.branch(Some(cond), here.wrapping_add(offset as u64), next, resolve);
            }
            Inst::BranchBit { nonzero, bit, rt, offset } => {
                b.get(RAX, rt, false);
                b.a.rr(true, &[0x0f, 0xba], 4, RAX);
                b.a.byte(bit);
                let cond = if nonzero { cc::B } else { cc::AE };
                if here.wrapping_add(offset as u64) == pc {
                    if let Some(done) = b.next_round(head, Some(cond), count) {
                        b.end_loop(done, next, resolve(next));
                        ended = true;
                        continue;
                    }
                }
                b.flush();
                b.branch(Some(cond), here.wrapping_add(offset as u64), next, resolve);
            }
            Inst::BranchReg { link, rn } => {
                b.get(RAX, rn, false);
                if link {
                    b.set_const(30, next);
                }
                b.flush();
                b.exit_indirect();
            }
            Inst::Svc(_) | Inst::Brk(_) | Inst::Undefined(_) => {
                b.flush();
                b.call_interpreter(word, here);
                b.leave_block();
            }
            _ => {
                let live = match *inst {
                    Inst::AddSub { set: true, sub, .. } => flags_live(steps[i + 1..].iter().copied(), next, sub, flags_wanted),
                    Inst::AddSubCarry { set: true, .. } | Inst::Logic { set: true, .. } => {
                        flags_live(steps[i + 1..].iter().copied(), next, false, flags_wanted)
                    }
                    _ => true,
                };
                b.warm.start();
                let fast = match *inst {
                    Inst::Float(w) => b.vector(w, here),
                    Inst::ZeroCacheLine { rt } => b.clear_line(rt, word, here),
                    _ => b.simple(inst, here, live) || b.memory(inst, word, here) || b.exclusive(inst, word, here) || b.exclusive_pair(inst, word, here) || b.ordered(inst, word, here) || b.swapped_parts(inst) || b.status(inst),
                };
                if !fast {
                    b.fallback(word, here);
                }
                if let Inst::Float(w) = *inst {
                    b.warm.done(w);
                }
                continue;
            }
        }
        ended = true;
    }
    if !ended {
        b.flush();
        let target = steps.last().map_or(pc, |s| s.pc.wrapping_add(4));
        b.exit_to(target, resolve(target));
    }

    b.a.land(out_of_budget);
    b.a.alu_mem_imm(Alu::Add, RBX, BUDGET, count);
    b.set_pc(pc);
    b.leave_block();
    if let Some(jump) = unusual_floats {
        b.a.land(jump);
        b.set_pc(pc);
        b.a.mov(true, RDI, RBX);
        b.a.load(RSI, RSP, 0);
        b.a.mov_imm(RDX, count as u64);
        b.a.call(common.interpret_many);
        b.leave_block();
    }
    b.emit_cold();
    b.emit_side_exits();
    b.emit_pauses(pc, count);
    // Slow paths are not in the order of their accesses.
    b.sites.sort_unstable();
    (Code { code: b.a.code, sites: b.sites, slow_paths: b.slow_paths }, b.used)
}

/// Whether code at `pc` may use the flags it starts with. Looks at a few instructions only.
pub fn flags_wanted(mem: &Memory, pc: u64, is_32: bool) -> bool {
    const LOOK: u64 = 12;
    let mut source = Source::new(mem, is_32);
    let steps = (0..LOOK).map_while(|i| {
        let pc = pc.wrapping_add(i * 4);
        let (inst, word) = source.at(pc)?;
        Some(Step { pc, word, inst, follow: !matches!(inst, Inst::Branch { .. } | Inst::BranchReg { .. }) })
    });
    // The host holds nothing useful there, so readers come from memory.
    let mut chained = false;
    flags_live_from(steps, pc, true, &mut chained, &|_| true)
}

/// Whether flags set just before `rest` have to be in memory. `after` is where the guest goes on if `rest` is empty, and
/// `sub` tells whether they come from a subtraction.
///
/// `wanted` tells the same for the start of another block. A block that ends in a branch only passes them on.
fn flags_live(rest: impl Iterator<Item = Step>, after: u64, sub: bool, wanted: &dyn Fn(u64) -> bool) -> bool {
    flags_live_from(rest, after, sub, &mut true, wanted)
}

/// `chained` is whether the host's flags are still those of the guest.
fn flags_live_from(
    rest: impl Iterator<Item = Step>,
    mut after: u64,
    sub: bool,
    chained: &mut bool,
    wanted: &dyn Fn(u64) -> bool,
) -> bool {
    for step in rest {
        let target = |offset: i64| step.pc.wrapping_add(offset as u64);
        let next = step.pc.wrapping_add(4);
        after = next;
        // Whether the host flags can answer. Only subtractions leave them right for unsigned higher and its opposite.
        let by_host = |cond: u8, chained: bool| chained && (sub || cond >> 1 != 4);
        match step.inst {
            Inst::AddSub { set: true, .. } | Inst::Logic { set: true, .. } => return false,
            ref inst if loops::keeps_flags(inst) => {}
            Inst::CondSelect { cond, .. } if by_host(cond, *chained) => {}
            Inst::CondCompare { cond, .. } if by_host(cond, *chained) => return false,
            // If this leaves, the flags are saved on the way out.
            Inst::BranchCond { cond, offset } if by_host(cond, *chained) => {
                if !step.follow {
                    return wanted(target(offset)) || wanted(next);
                }
            }
            Inst::AddSub { .. } | Inst::Logic { .. } | Inst::MoveWide { .. } => *chained = false,
            Inst::Bitfield { .. } | Inst::Extract { .. } | Inst::MulAdd { .. } | Inst::MulAddLong { .. } => *chained = false,
            Inst::MulHigh { .. } | Inst::Unary { .. } | Inst::Binary { .. } => *chained = false,
            // These can fault, but then the guest is at its end, and nobody asks for its flags.
            Inst::Load { .. } | Inst::LoadPair { .. } | Inst::Store { .. } | Inst::StorePair { .. } => *chained = false,
            Inst::LoadExclusive { .. } | Inst::StoreExclusive { .. } => *chained = false,
            Inst::StoreRelease { .. } | Inst::Barrier => *chained = false,
            Inst::ReadSystem { reg, .. } if reg != NZCV => *chained = false,
            Inst::WriteSystem { reg: NZCV, .. } => return false,
            Inst::BranchZero { offset, .. } | Inst::BranchBit { offset, .. } => {
                *chained = false;
                if wanted(target(offset)) {
                    return true;
                }
                if !step.follow {
                    return wanted(next);
                }
            }
            Inst::Branch { .. } if step.follow => {}
            Inst::Branch { offset, .. } => return wanted(target(offset)),
            // Readers, exits, and anything that can stop the guest here.
            _ => return true,
        }
    }
    wanted(after)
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
        self.used.any |= 1 << guest;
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
        self.used.written |= 1 << guest;
        self.near[guest as usize] = UNCHECKED;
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

    pub(super) fn set(&mut self, guest: u8, src: u8, sp: bool) {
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

    pub(super) fn cached(&self, dirty_only: bool) -> Cached {
        self.slots.map(|s| s.guest.filter(|_| s.dirty || !dirty_only).unwrap_or(NO_GUEST))
    }

    pub(super) fn write_back(&mut self, cached: Cached) {
        for (guest, host) in cached.into_iter().zip(POOL) {
            if guest != NO_GUEST {
                self.a.store(RBX, x(guest), host);
            }
        }
    }

    /// Writes changed registers back. The cached copies stay valid.
    fn flush(&mut self) {
        self.write_back(self.cached(true));
        for slot in &mut self.slots {
            slot.dirty = false;
        }
    }

    // Leaving the block.

    fn set_pc(&mut self, pc: u64) {
        self.a.mov_imm(RAX, pc);
        self.a.store(RBX, PC, RAX);
    }

    pub(super) fn leave_at_rax(&mut self) {
        self.a.store(RBX, PC, RAX);
        self.leave_block();
    }

    /// Goes on after a loop, from where its last round jumped.
    fn end_loop(&mut self, done: Option<Jump>, next: u64, code: Option<u64>) {
        if let Some(done) = done {
            self.a.land(done);
            self.flush();
            self.exit_to(next, code);
        }
    }

    fn leave_block(&mut self) {
        self.a.mov_imm(RAX, 0);
        self.a.jump_to(self.common.leave);
    }

    fn exit_to(&mut self, pc: u64, code: Option<u64>) {
        if let Some(code) = code {
            self.a.jump_to(code);
            return;
        }
        // The dispatcher patches this jump, which first goes to the code just after it. Other cores may run it meanwhile.
        while (self.a.here() + 1) % 8 > 4 {
            self.a.byte(0x90);
        }
        let site = self.a.here();
        let jump = self.a.jump();
        self.a.land(jump);
        self.set_pc(pc);
        self.a.address_of(RAX, site);
        self.a.jump_to(self.common.leave);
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
    fn exit_indirect(&mut self) {
        const _: () = assert!(size_of::<JumpEntry>() == 16 && offset_of!(JumpEntry, code) == 8);
        self.a.mov(true, RCX, RAX);
        self.a.shift_imm(self.common.place_shift > 2, 5, RCX, self.common.place_shift);
        self.a.alu_imm(false, Alu::And, RCX, JUMP_CACHE_LEN as i32 - 1);
        self.a.shift_imm(false, 4, RCX, 4);
        self.a.load(RDX, RBX, JUMP_CACHE);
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
        self.a.call(self.common.interpret);
        self.warm.cool_all();
    }

    fn fallback(&mut self, word: u32, pc: u64) {
        self.flush();
        self.call_interpreter(word, pc);
        self.a.test(false, RAX, RAX);
        let ok = self.a.jump_if(cc::E);
        self.leave_block();
        self.a.land(ok);
        self.slots = Default::default();
        self.used.forgets = true;
        self.near = [UNCHECKED; 32];
        self.flags = HostFlags::Unknown;
    }

    /// Sends `jumps` to the interpreter, which runs the instruction and comes back here.
    pub(super) fn cold_path(&mut self, jumps: Vec<Jump>, word: u32, pc: u64) {
        let save = self.cached(true);
        self.cold_path_saving(jumps, save, word, pc);
    }

    /// The same, with the registers that were not written back yet when the jumps happened.
    pub(super) fn cold_path_saving(&mut self, jumps: Vec<Jump>, save: Cached, word: u32, pc: u64) {
        if !jumps.is_empty() {
            let (resume, reload) = (self.a.here(), self.cached(false));
            self.cold.push(Cold { jumps, sites: Vec::new(), save, reload, word, pc, resume, warm: self.warm.all() });
        }
    }

    /// Leaves the block if `jump` happens, with the registers as they are now.
    fn side_exit(&mut self, jump: Jump, rest: i32, flags: HostFlags, target: Option<(u64, Option<u64>)>) {
        let save = self.cached(true);
        self.side_exits.push(SideExit { jump, save, rest, flags, target });
    }

    fn emit_side_exits(&mut self) {
        for exit in std::mem::take(&mut self.side_exits) {
            self.a.land(exit.jump);
            if exit.flags != HostFlags::Unknown {
                self.store_flags(exit.flags);
            }
            self.write_back(exit.save);
            self.a.alu_mem_imm(Alu::Add, RBX, BUDGET, exit.rest);
            match exit.target {
                Some((pc, code)) => self.exit_to(pc, code),
                None => self.exit_indirect(),
            }
        }
    }

    fn emit_cold(&mut self) {
        for cold in std::mem::take(&mut self.cold) {
            for jump in cold.jumps {
                self.a.land(jump);
            }
            let here = self.a.here();
            self.sites.extend(cold.sites.into_iter().map(|site| (site, here)));
            let number = self.common.slow_paths + self.slow_paths.len();
            self.a.call(self.common.slow);
            self.a.code.extend_from_slice(&(number as u32).to_le_bytes());
            let resume = if cold.warm.is_empty() { cold.resume } else { self.a.here() };
            if !cold.warm.is_empty() {
                self.warm_up(cold.warm, cold.resume);
            }
            self.slow_paths.push(SlowPath {
                save: cold.save,
                reload: cold.reload,
                word: cold.word,
                pc: cold.pc,
                resume,
            });
        }
    }

    // Flags.

    fn save_flags(&mut self, kind: HostFlags, live: bool) {
        if live {
            self.store_flags(kind);
        }
        self.flags = kind;
        self.flags_saved = live;
    }

    /// Notes that the flags in memory are the newest.
    pub(super) fn flags_written(&mut self) {
        self.flags_saved = true;
    }

    fn store_flags(&mut self, kind: HostFlags) {
        let carry = if kind == HostFlags::Sub { cc::AE } else { cc::B };
        for (cond, at) in [(cc::S, FLAG_N), (cc::E, FLAG_Z), (carry, FLAG_C), (cc::O, FLAG_V)] {
            self.a.rm(false, &[0x0f, 0x90 | cond], 0, RBX, at);
        }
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
                assert!(self.flags_saved, "a condition was to be read that nobody saved");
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
            Inst::ReadSystem { reg: reg @ (TPIDR | TPIDRRO), rt } => {
                if rt != 31 {
                    let at = if reg == TPIDR { offset_of!(Cpu, tpidr) } else { offset_of!(Cpu, tpidrro) };
                    let dst = self.host(rt, false);
                    self.a.load(dst, RBX, at as i32);
                    self.mark_dirty(rt);
                }
                self.flags = before;
            }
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
                        let near = self.near[rn as usize];
                        self.a.rm(wide, &[0x8d], dst, src, v);
                        self.mark_dirty(rd);
                        if wide {
                            self.near[rd as usize] = near.saturating_add(v.saturating_abs());
                        }
                        self.flags = before;
                        return true;
                    }
                }
                let plain = match op {
                    Operand::Shifted { rm, shift: Shift::Lsl, amount } if amount <= 3 => Some((rm, amount)),
                    Operand::Extended { rm, option, amount } if option & 3 == 3 && amount <= 3 => Some((rm, amount)),
                    _ => None,
                };
                if set && sub && rd == 31 && (rn != 31 || sp) {
                    // A comparison, which needs no copy.
                    match (op, plain) {
                        (Operand::Imm(v), _) if !wide || v as i64 == v as i32 as i64 => {
                            let left = self.host(rn, true);
                            self.a.alu_imm(wide, Alu::Cmp, left, v as i32);
                            self.save_flags(HostFlags::Sub, live);
                            return true;
                        }
                        (_, Some((rm, 0))) if rm != 31 => {
                            let (left, right) = (self.host(rn, true), self.host(rm, true));
                            self.a.alu(wide, Alu::Cmp, left, right);
                            self.save_flags(HostFlags::Sub, live);
                            return true;
                        }
                        _ => {}
                    }
                }
                if let (false, Some((rm, amount))) = (set || rd == 31 && !sp || rn == 31 && !sp, plain) {
                    if rm != 31 && !sub {
                        let (left, right) = (self.host(rn, true), self.host(rm, true));
                        let dst = self.host(rd, false);
                        self.a.rx(wide, &[0x8d], dst, (left, right, amount, 0));
                        self.mark_dirty(rd);
                        self.flags = before;
                        return true;
                    }
                    if rm != 31 && amount == 0 && rd != rm {
                        let (left, right) = (self.host(rn, true), self.host(rm, true));
                        let dst = self.host(rd, false);
                        self.a.mov(true, dst, left);
                        self.a.alu(wide, Alu::Sub, dst, right);
                        self.mark_dirty(rd);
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
                let plain = match op {
                    Operand::Shifted { rm, amount: 0, .. } if rm != 31 && !invert => Some(rm),
                    _ => None,
                };
                let short = match op {
                    Operand::Imm(v) if !invert && (!wide || v as i64 == v as i32 as i64) => Some(v as i32),
                    _ => None,
                };
                let alu = match kind {
                    Logic::And => Alu::And,
                    Logic::Orr => Alu::Or,
                    Logic::Eor => Alu::Xor,
                };
                if let (Logic::Orr, 31, Some(rm), false) = (kind, rn, plain, set) {
                    // A move.
                    if rd != 31 {
                        let near = self.near[rm as usize];
                        let src = self.host(rm, true);
                        let dst = self.host(rd, false);
                        self.a.mov(wide, dst, src);
                        self.mark_dirty(rd);
                        if wide {
                            self.near[rd as usize] = near;
                        }
                    }
                    self.flags = before;
                    return true;
                }
                if let (true, 31, Logic::And, Some(rm)) = (set, rd, kind, plain) {
                    if rn != 31 {
                        // A test of bits.
                        let (left, right) = (self.host(rn, true), self.host(rm, true));
                        self.a.test(wide, left, right);
                        self.save_flags(HostFlags::Add, live);
                        return true;
                    }
                }
                if !set && rn != 31 && (rd != 31 || to_sp) && (plain.is_some() || short.is_some()) {
                    let left = self.host(rn, true);
                    let right = plain.map(|rm| self.host(rm, true));
                    let dst = self.host(rd, false);
                    match right {
                        Some(right) if dst == right => self.a.alu(wide, alu, dst, left),
                        _ => {
                            self.a.mov(true, dst, left);
                            match right {
                                Some(right) => self.a.alu(wide, alu, dst, right),
                                None => self.a.alu_imm(wide, alu, dst, short.unwrap_or(0)),
                            }
                        }
                    }
                    self.mark_dirty(rd);
                    return true;
                }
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
                let extend: Option<(bool, &[u8])> = match (kind, immr, imms) {
                    (Field::Unsigned, 0, 7) => Some((false, &[0x0f, 0xb6])),
                    (Field::Unsigned, 0, 15) => Some((false, &[0x0f, 0xb7])),
                    (Field::Signed, 0, 7) => Some((wide, &[0x0f, 0xbe])),
                    (Field::Signed, 0, 15) => Some((wide, &[0x0f, 0xbf])),
                    (Field::Signed, 0, 31) if wide => Some((true, &[0x63])),
                    _ => None,
                };
                if let (Some((wide, code)), true) = (extend, rn != 31 && rd != 31) {
                    let src = self.host(rn, true);
                    let dst = self.host(rd, false);
                    self.a.rr(wide, code, dst, src);
                    self.mark_dirty(rd);
                    self.flags = before;
                    return true;
                }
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
                    (Unary::Rbit, _) => {
                        self.get(RAX, rn, false);
                        // Turn the bytes around, then the halves, quarters and bits in each.
                        self.a.rr(wide, &[0x0f], 1, RAX);
                        for (by, mask) in [(4, 0x0f0f_0f0f_0f0f_0f0f), (2, 0x3333_3333_3333_3333), (1, 0x5555_5555_5555_5555u64)] {
                            self.a.mov_imm(RDX, if wide { mask } else { mask as u32 as u64 });
                            self.a.mov(true, RCX, RAX);
                            self.a.shift_imm(true, 5, RCX, by);
                            self.a.alu(true, Alu::And, RCX, RDX);
                            self.a.alu(true, Alu::And, RAX, RDX);
                            self.a.shift_imm(true, 4, RAX, by);
                            self.a.alu(true, Alu::Or, RAX, RCX);
                        }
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
    pub(super) fn memory(&mut self, inst: &Inst, word: u32, pc: u64) -> bool {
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
        let bytes = regs.len() as i32 * (1 << size);
        // An offset from the base, or none if there is an index.
        let offset = match addr {
            Addr::Offset(o) | Addr::Pre(o) => Some(o as i32),
            Addr::Post(_) => Some(0),
            Addr::Register { .. } if index.is_none() => Some(0),
            Addr::Register { .. } => None,
        };
        // Accesses to two pages take the slow path, as the second may fault after the first was written. The guest's
        // stack does not end in the middle of a pair.
        let whole = regs.len() == 2 && !load && rn != 31;
        let near = self.near[rn as usize];
        let (at, jumps, start) = match offset {
            Some(o) if self.common.direct && !whole && near.saturating_add(o.abs()) < GUARD - 32 => ((R12, base), Vec::new(), o),
            _ => {
                match (offset, addr) {
                    (Some(0), _) => self.a.mov(true, RAX, base),
                    (Some(o), _) => self.a.rm(true, &[0x8d], RAX, base, o),
                    (_, Addr::Register { option, amount, .. }) => {
                        let index = index.expect("there is an index without an offset");
                        let index = if option & 3 == 3 { index } else {
                            self.a.mov(true, RCX, index);
                            self.extend(RCX, option, 0);
                            RCX
                        };
                        if amount <= 3 {
                            self.a.rx(true, &[0x8d], RAX, (base, index, amount, 0));
                        } else {
                            self.a.mov(true, RCX, index);
                            self.a.shift_imm(true, 4, RCX, amount);
                            self.a.rx(true, &[0x8d], RAX, (base, RCX, 0, 0));
                        }
                    }
                    _ => unreachable!("only indexed addresses have no offset"),
                }
                let (at, jumps) = if self.common.direct { self.window_address(whole, bytes) } else { self.walk(load, bytes) };
                if let Some(o) = offset {
                    self.near[rn as usize] = o.abs();
                }
                (at, jumps, 0)
            }
        };
        let at = |i: usize| (at.0, at.1, 0, start + ((i as i32) << size));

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
                } else if vector && size >= 2 {
                    self.a.sse_index(scalar(size == 3), &[0x0f, 0x10], i as u8, at(i));
                } else {
                    // Loads to the zero register still have to touch memory, as they can fault.
                    let dst = if pair { SCRATCH[i] } else { host.unwrap_or(RAX) };
                    // The address of a page table walk is in RCX, which the second load may replace.
                    self.load_int(size, kind, dst, at(i));
                }
            }
            for (i, (&guest, &host)) in regs.iter().zip(&hosts).enumerate() {
                if vector && size >= 2 {
                    self.a.rm(false, &[0x0f, 0x11], i as u8, RBX, v(guest));
                    self.keep(guest, i as u8, 8 << size);
                } else if vector {
                    self.warm.written(guest);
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
                if let Some((xmm, _)) = self.find(guest).filter(|_| vector && size >= 2) {
                    sites.push(self.a.here());
                    match size {
                        4 => self.a.rx(false, &[0x0f, 0x11], xmm, at(i)),
                        _ => self.a.sse_index(scalar(size == 3), &[0x0f, 0x11], xmm, at(i)),
                    }
                    continue;
                }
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
        if !self.common.direct {
            sites.clear();
        }
        if let Some(offset) = writeback {
            self.a.alu_imm(true, Alu::Add, base, offset);
            let near = self.near[rn as usize];
            self.mark_dirty(rn);
            self.near[rn as usize] = near.saturating_add(offset.abs());
        }
        let (resume, reload) = (self.a.here(), self.cached(false));
        self.cold.push(Cold { jumps, sites, save, reload, word, pc, resume, warm: self.warm.all() });
        self.flags = HostFlags::Unknown;
        true
    }

    /// Loads and stores that notice whether something else wrote in between. Comparing the memory with what was
    /// read is enough. `false` if there is no fast path.
    fn exclusive(&mut self, inst: &Inst, word: u32, pc: u64) -> bool {
        if !self.common.direct {
            return false;
        }
        let at = (R12, RDX, 0, 0);
        match *inst {
            Inst::LoadExclusive { size, pair: false, rt, rn, .. } => {
                let base = self.host(rn, true);
                let host = (rt != 31).then(|| self.host(rt, false));
                self.a.mov(true, RAX, base);
                let (_, jumps) = self.window_address(false, 1 << size);
                let save = self.cached(true);
                let sites = vec![self.a.here()];
                self.load_int(size, Kind::Int, RAX, at);
                self.a.store(RBX, EXCLUSIVE_AT, base);
                self.store_const(EXCLUSIVE_BYTES, 1 << size);
                self.a.store(RBX, EXCLUSIVE_VALUE, RAX);
                self.store_const(EXCLUSIVE_VALUE + 8, 0);
                if let Some(host) = host {
                    self.a.mov(true, host, RAX);
                    self.mark_dirty(rt);
                }
                let (resume, reload) = (self.a.here(), self.cached(false));
                self.cold.push(Cold { jumps, sites, save, reload, word, pc, resume, warm: self.warm.all() });
            }
            Inst::LoadExclusive { size: 3, pair: true, rt, rt2, rn } if rt != rt2 => {
                // Two steps are enough, as storing compares both.
                let base = self.host(rn, true);
                let hosts = [rt, rt2].map(|r| (r != 31).then(|| self.host(r, false)));
                self.a.mov(true, RAX, base);
                let (_, jumps) = self.window_address(false, 16);
                let save = self.cached(true);
                let mut sites = vec![self.a.here()];
                self.load_int(3, Kind::Int, RCX, (R12, RDX, 0, 8));
                sites.push(self.a.here());
                self.load_int(3, Kind::Int, RAX, at);
                self.a.store(RBX, EXCLUSIVE_AT, base);
                self.store_const(EXCLUSIVE_BYTES, 16);
                self.a.store(RBX, EXCLUSIVE_VALUE, RAX);
                self.a.store(RBX, EXCLUSIVE_VALUE + 8, RCX);
                for ((host, from), guest) in hosts.into_iter().zip([RAX, RCX]).zip([rt, rt2]) {
                    if let Some(host) = host {
                        self.a.mov(true, host, from);
                        self.mark_dirty(guest);
                    }
                }
                let (resume, reload) = (self.a.here(), self.cached(false));
                self.cold.push(Cold { jumps, sites, save, reload, word, pc, resume, warm: self.warm.all() });
            }
            Inst::StoreExclusive { size, pair: false, rs, rt, rn, .. } if rs != rt && rs != rn && rs != 31 => {
                let base = self.host(rn, true);
                let source = (rt != 31).then(|| self.host(rt, true));
                let status = self.host(rs, false);
                self.a.mov(true, RAX, base);
                let (_, jumps) = self.window_address(false, 1 << size);
                let save = self.cached(true);
                let mut sites = Vec::new();
                let mut lost = Vec::new();
                self.a.rm(true, &[0x3b], base, RBX, EXCLUSIVE_AT);
                lost.push(self.a.jump_if(cc::NE));
                self.a.alu_mem_imm(Alu::Cmp, RBX, EXCLUSIVE_BYTES, 1 << size);
                lost.push(self.a.jump_if(cc::NE));
                self.a.load(RAX, RBX, EXCLUSIVE_VALUE);
                if source.is_none() {
                    self.a.mov_imm(RCX, 0);
                }
                sites.push(self.a.here());
                self.compare_exchange(size, source.unwrap_or(RCX), at);
                lost.push(self.a.jump_if(cc::NE));
                self.a.mov_imm(status, 0);
                let done = self.a.jump();
                for jump in lost {
                    self.a.land(jump);
                }
                self.a.mov_imm(status, 1);
                self.a.land(done);
                self.store_const(EXCLUSIVE_BYTES, 0);
                self.mark_dirty(rs);
                let (resume, reload) = (self.a.here(), self.cached(false));
                self.cold.push(Cold { jumps, sites, save, reload, word, pc, resume, warm: self.warm.all() });
            }
            _ => return false,
        }
        self.flags = HostFlags::Unknown;
        true
    }

    pub(super) fn store_const(&mut self, at: i32, value: i32) {
        self.a.rm(true, &[0xc7], 0, RBX, at);
        self.a.code.extend_from_slice(&value.to_le_bytes());
    }

    /// Turns the guest address in RAX into the registers of a host one, for the window. Uses RCX.
    /// With `whole`, accesses to two pages take the slow path, as the second may fault after the first was written.
    pub(super) fn window_address(&mut self, whole: bool, bytes: i32) -> ((u8, u8), Vec<Jump>) {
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
    pub(super) fn walk(&mut self, load: bool, bytes: i32) -> ((u8, u8), Vec<Jump>) {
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

    pub(super) fn load_int(&mut self, size: u8, kind: Kind, dst: u8, at: (u8, u8, u8, i32)) {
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

    pub(super) fn store_int(&mut self, size: u8, src: u8, at: (u8, u8, u8, i32)) {
        if size == 1 {
            self.a.byte(0x66);
        }
        self.a.rx(size == 3, if size == 0 { &[0x88] } else { &[0x89] }, src, at);
    }
}
