// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/mod.rs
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

//! x86-64 JIT.
//!
//! Code is compiled one block at a time, up to the first branch. Inside a block guest registers live in host
//! registers. Blocks jump straight to each other: constant targets are patched in once compiled, and register
//! targets go through a small hash table. Anything without a fast path calls the interpreter for one instruction.
//!
//! Host registers in compiled code: RBX points to `Cpu`, R12 to guest address 0 or, if the host cannot show guest
//! memory like that, R12 and R13 to the read and write page tables, and
//! `[rsp]` to `Memory`. RAX, RCX and RDX are scratch, and the rest hold guest registers.

mod arena;
mod asm;
mod emit;
mod fault;
#[cfg(feature = "profile")]
pub mod profile;
mod vector;

use std::collections::HashMap;

use crate::decode::decode;
use crate::interp;
use crate::mem::Memory;
use crate::{Cpu, Stop};
use arena::Arena;
use asm::{Asm, R12, R13, RBP, RBX, RCX, RDI, RDX, RSI};

const JUMP_CACHE_LEN: usize = 4096;
/// Not an instruction address, so it never matches a lookup.
const NO_PC: u64 = u64::MAX;

#[derive(Clone, Copy)]
#[repr(C)]
struct JumpEntry {
    pc: u64,
    code: u64,
}

/// Arguments: CPU, code to run, read table, write table, memory. Returns the jump to patch, or 0.
type Enter = unsafe extern "sysv64" fn(*mut Cpu, u64, *const u8, *const u8, *mut Memory) -> u64;

pub struct Jit {
    arena: Arena,
    blocks: HashMap<u64, u64>,
    jump_cache: Box<[JumpEntry]>,
    enter: Enter,
    features: vector::Features,
    /// Whether the code uses the memory window.
    direct: bool,
    /// Accesses to the window that may fault.
    sites: fault::Sites,
    leave: u64,
    /// Bytes of the arena taken by the entry code, which outlives the blocks.
    fixed: usize,
}

impl Jit {
    pub fn new() -> std::io::Result<Jit> {
        let mut arena = Arena::new()?;
        let mut a = Asm::new(arena.next());
        const SAVED: [u8; 6] = [RBX, RBP, R12, R13, 14, 15];
        for r in SAVED {
            a.code.extend_from_slice(&[0x40 | r >> 3, 0x50 | r & 7]);
        }
        // Six pushes and this one leave the stack 16-byte aligned for calls.
        a.code.extend_from_slice(&[0x41, 0x50]);
        a.mov(true, RBX, RDI);
        a.mov(true, R12, RDX);
        a.mov(true, R13, RCX);
        a.rr(false, &[0xff], 4, RSI);
        let leave = a.here();
        a.code.extend_from_slice(&[0x59]);
        for r in SAVED.into_iter().rev() {
            a.code.extend_from_slice(&[0x40 | r >> 3, 0x58 | r & 7]);
        }
        a.byte(0xc3);
        let entry = arena.next();
        assert!(arena.push(&a.code));
        let fixed = arena.used();
        Ok(Jit {
            arena,
            blocks: HashMap::new(),
            jump_cache: vec![JumpEntry { pc: NO_PC, code: 0 }; JUMP_CACHE_LEN].into_boxed_slice(),
            // SAFETY: the code just written follows this signature.
            enter: unsafe { std::mem::transmute::<u64, Enter>(entry) },
            features: vector::Features::detect(),
            direct: false,
            sites: fault::Sites::new(),
            leave,
            fixed,
        })
    }

    /// Runs up to `limit` instructions, like `interp::run`.
    pub fn run(&mut self, cpu: &mut Cpu, mem: &mut Memory, limit: u64) -> Option<Stop> {
        #[cfg(feature = "profile")]
        {
            let start = std::time::Instant::now();
            let stop = self.run_blocks(cpu, mem, limit);
            profile::add(&profile::GUEST[0], start.elapsed().as_nanos() as u64);
            profile::add(&profile::GUEST[1], limit - cpu.budget.max(0) as u64);
            profile::add(&profile::GUEST[2], 1);
            stop
        }
        #[cfg(not(feature = "profile"))]
        self.run_blocks(cpu, mem, limit)
    }

    fn run_blocks(&mut self, cpu: &mut Cpu, mem: &mut Memory, limit: u64) -> Option<Stop> {
        cpu.budget = limit.min(i64::MAX as u64) as i64;
        cpu.stop = None;
        let mut link = 0;
        if self.direct != mem.window().is_some() {
            self.clear();
            self.direct = !self.direct;
        }
        loop {
            if mem.take_code_changed() {
                self.clear();
                link = 0;
            }
            let code = match self.blocks.get(&cpu.pc) {
                Some(&code) => Some(code),
                None => {
                    let before = self.arena.used();
                    let code = self.compile(mem, cpu.pc);
                    if self.arena.used() < before {
                        // Compiling emptied a full arena, and the jump to patch went with it.
                        link = 0;
                    }
                    code
                }
            };
            // Without a readable instruction, the interpreter reports the fault.
            let Some(code) = code else { return interp::run(cpu, mem, cpu.budget as u64) };
            if link != 0 {
                self.arena.patch_jump(link, code);
            }
            self.jump_cache[(cpu.pc >> 2) as usize % JUMP_CACHE_LEN] = JumpEntry { pc: cpu.pc, code };

            let (read, write) = mem.window().map_or(mem.tables(), |w| (w, std::ptr::null()));
            let pc = cpu.pc;
            let budget = cpu.budget;
            // SAFETY: `code` is a live block, compiled for exactly this register convention.
            link = fault::guarded(&self.sites, || unsafe { (self.enter)(cpu, code, read, write, mem) });
            if let Some(stop) = cpu.stop.take() {
                return Some(stop);
            }
            if cpu.pc == pc && cpu.budget == budget || cpu.budget == 0 {
                // The next block is longer than what is left.
                return interp::run(cpu, mem, cpu.budget as u64);
            }
        }
    }

    fn clear(&mut self) {
        self.arena.truncate(self.fixed);
        self.blocks.clear();
        self.sites.clear();
        self.jump_cache.fill(JumpEntry { pc: NO_PC, code: 0 });
    }

    fn compile(&mut self, mem: &Memory, pc: u64) -> Option<u64> {
        #[cfg(feature = "profile")]
        profile::BLOCKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let words = emit::fetch(mem, pc);
        if words.is_empty() {
            return None;
        }
        loop {
            let at = self.arena.next();
            let cache = self.jump_cache.as_ptr() as u64;
            let wanted = |pc| emit::flags_wanted(mem, pc);
            let (features, direct) = (self.features, self.direct);
            let (code, sites) = emit::block(&words, pc, at, self.leave, cache, &self.blocks, features, direct, &wanted);
            if self.arena.push(&code) {
                self.blocks.insert(pc, at);
                self.sites.extend(sites);
                return Some(at);
            }
            self.clear();
        }
    }
}

/// Interprets one instruction for compiled code. Nonzero means that the block has to be left.
unsafe extern "sysv64" fn interpret(cpu: *mut Cpu, mem: *mut Memory, word: u32, pc: u64) -> u32 {
    // SAFETY: compiled code passes on the pointers `run` was given, and holds no references itself.
    let (cpu, mem) = unsafe { (&mut *cpu, &mut *mem) };
    cpu.pc = pc;
    #[cfg(feature = "profile")]
    let _timer = profile::Timer::new(word);
    match interp::execute(cpu, mem, decode(word)) {
        Ok(()) => mem.code_changed() as u32,
        Err(stop) => {
            cpu.stop = Some(stop);
            1
        }
    }
}

