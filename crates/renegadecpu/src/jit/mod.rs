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
//! Code is compiled one block at a time. A block follows calls and the usual way through branches, and leaves in the
//! middle if the guest goes elsewhere. Inside a block guest registers live in host registers. Blocks jump straight to each other: constant targets are patched in once compiled, and register
//! targets go through a small hash table. Anything without a fast path calls the interpreter for one instruction.
//!
//! Host registers in compiled code: RBX points to `Cpu`, R12 to guest address 0 or, if the host cannot show guest
//! memory like that, R12 and R13 to the read and write page tables, and
//! `[rsp]` to `Memory`. RAX, RCX and RDX are scratch, and the rest hold guest registers.

mod arena;
mod asm;
mod cache;
mod convert;
mod emit;
mod fault;
#[cfg(feature = "profile")]
pub mod profile;
mod interleaved;
mod lanes;
mod loops;
mod structures;
mod vector;

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::decode::decode;
use crate::interp;
use crate::mem::Memory;
use crate::{Cpu, Stop};
use arena::Arena;
use asm::{cc, Asm, R12, R13, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};

const JUMP_CACHE_LEN: usize = 1 << 16;

#[derive(Clone, Copy)]
#[repr(C)]
struct JumpEntry {
    pc: u64,
    code: u64,
}

impl JumpEntry {
    /// An entry for a place in the table where nothing is yet. Its address belongs to the place next to it, so that no
    /// lookup finds it, whatever address the guest jumps to.
    fn empty(place: usize) -> JumpEntry {
        JumpEntry { pc: (place as u64 ^ 1) << 2, code: 0 }
    }
}

/// Arguments: CPU, code to run, read table, write table, memory. Returns the jump to patch, or 0.
type Enter = unsafe extern "sysv64" fn(*mut Cpu, u64, *const u8, *const u8, *mut Memory) -> u64;

/// Spreads instruction addresses. Guests cannot gain anything from collisions, so this only has to be quick.
#[derive(Default)]
struct AddressHasher(u64);

impl Hasher for AddressHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }

    fn write_u64(&mut self, v: u64) {
        let mixed = (self.0 ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = mixed ^ mixed >> 32;
    }
}

/// Host addresses of compiled blocks by their guest addresses.
type Blocks = HashMap<u64, u64, BuildHasherDefault<AddressHasher>>;

/// An instruction that the interpreter runs if its fast path cannot.
struct SlowPath {
    /// For each host register that can hold a guest one: which one has to be written back before, and which one has to
    /// be read again after. `NO_GUEST` if none.
    save: [u8; 9],
    reload: [u8; 9],
    word: u32,
    pc: u64,
    /// Where compiled code goes on.
    resume: u64,
}

/// Bytes of the arena for code that all blocks share.
const FIXED: usize = 512;

const NO_GUEST: u8 = 0xff;

/// What all blocks need to know.
#[derive(Clone, Copy)]
struct Common {
    /// Code that returns to Rust.
    leave: u64,
    /// Code that slow paths call, with their number after the call.
    slow: u64,
    /// How many slow paths there are already.
    slow_paths: usize,
    /// Code that goes on to the functions with these names.
    interpret: u64,
    interpret_many: u64,
    features: vector::Features,
    direct: bool,
}

pub struct Jit {
    arena: Arena,
    blocks: Blocks,
    jump_cache: Box<[JumpEntry]>,
    enter: Enter,
    features: vector::Features,
    /// Whether the code uses the memory window.
    direct: bool,
    /// Accesses to the window that may fault.
    sites: fault::Sites,
    slow_paths: Vec<SlowPath>,
    leave: u64,
    slow: u64,
    interpret: u64,
    interpret_many: u64,
    cache: Option<cache::Cache>,
    /// Whether nothing is known about the guest code yet, as there is none or it changed.
    is_fresh: bool,
    /// Bytes of the arena taken by the entry code, which outlives the blocks.
    fixed: usize,
}

impl Jit {
    pub fn new() -> std::io::Result<Jit> {
        #[cfg(all(feature = "profile", windows))]
        if std::env::var_os("RENEGADE_SAMPLES").is_some() {
            profile::sampler::start();
        }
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

        // Slow paths. The return address points to their number.
        let slow = a.here();
        a.code.push(0x58);
        for (i, host) in emit::POOL.into_iter().enumerate() {
            a.store(RBX, emit::SPILL + i as i32 * 8, host);
        }
        a.rm(false, &[0x8b], RDX, RAX, 0);
        a.mov(true, RDI, RBX);
        a.load(RSI, RSP, 0);
        a.mov_imm(RAX, slow_path as *const () as u64);
        a.rr(false, &[0xff], 2, RAX);
        a.test(true, RAX, RAX);
        let go_on = a.jump_if(cc::NE);
        a.jump_to(leave);
        a.land(go_on);
        for (i, host) in emit::POOL.into_iter().enumerate() {
            a.load(host, RBX, emit::SPILL + i as i32 * 8);
        }
        a.rr(false, &[0xff], 4, RAX);

        // Blocks only know distances, so that they also work in another arena.
        let [interpret, interpret_many] = [interpret as *const () as u64, interpret_many as *const () as u64].map(|f| {
            a.code.resize(a.code.len().next_multiple_of(64), 0xcc);
            let at = a.here();
            a.mov_imm(RAX, f);
            a.rr(false, &[0xff], 4, RAX);
            at
        });
        // The same length for every address that the functions can have.
        assert!(a.code.len() < FIXED);
        a.code.resize(FIXED, 0xcc);

        let entry = arena.next();
        assert!(arena.push(&a.code));
        let fixed = arena.used();
        Ok(Jit {
            arena,
            blocks: Blocks::default(),
            jump_cache: (0..JUMP_CACHE_LEN).map(JumpEntry::empty).collect(),
            // SAFETY: the code just written follows this signature.
            enter: unsafe { std::mem::transmute::<u64, Enter>(entry) },
            features: vector::Features::detect(),
            direct: false,
            sites: fault::Sites::new(),
            slow_paths: Vec::new(),
            leave,
            slow,
            interpret,
            interpret_many,
            cache: None,
            is_fresh: true,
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
            self.is_fresh = true;
        }
        loop {
            if mem.take_code_changed() {
                self.clear();
                self.is_fresh = true;
                link = 0;
            }
            if std::mem::take(&mut self.is_fresh) {
                self.restore(mem);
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
            cpu.slow_paths = self.slow_paths.as_ptr() as u64;
            cpu.jump_cache = self.jump_cache.as_ptr() as u64;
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
        self.slow_paths.clear();
        for (place, entry) in self.jump_cache.iter_mut().enumerate() {
            *entry = JumpEntry::empty(place);
        }
    }

    fn compile(&mut self, mem: &Memory, pc: u64) -> Option<u64> {
        #[cfg(feature = "profile")]
        profile::BLOCKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let steps = emit::fetch(mem, pc);
        if steps.is_empty() {
            return None;
        }
        loop {
            let at = self.arena.next();
            let common = Common {
                leave: self.leave,
                slow: self.slow,
                slow_paths: self.slow_paths.len(),
                interpret: self.interpret,
                interpret_many: self.interpret_many,
                features: self.features,
                direct: self.direct,
            };
            let wanted = |pc| emit::flags_wanted(mem, pc);
            let block = emit::block(&steps, pc, at, common, &self.blocks, &wanted);
            if self.arena.push(&block.code) {
                self.blocks.insert(pc, at);
                self.sites.extend(block.sites);
                self.slow_paths.extend(block.slow_paths);
                return Some(at);
            }
            self.clear();
        }
    }
}

#[cfg(all(feature = "profile", windows))]
impl Drop for Jit {
    fn drop(&mut self) {
        if let Ok(folder) = std::env::var("RENEGADE_SAMPLES") {
            profile::sampler::save(&folder, self.arena.base(), self.arena.code(), self.blocks.iter());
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


/// Runs a slow path. Returns where compiled code goes on, or 0 if the block has to be left.
unsafe extern "sysv64" fn slow_path(cpu: *mut Cpu, mem: *mut Memory, number: u32) -> u64 {
    // SAFETY: as above. The list does not change while compiled code runs, and the number comes from the block.
    unsafe {
        let path = &*((*cpu).slow_paths as *const SlowPath).add(number as usize);
        for (guest, value) in path.save.into_iter().zip((*cpu).spill) {
            if guest != NO_GUEST {
                (*cpu).x[guest as usize] = value;
            }
        }
        if interpret(cpu, mem, path.word, path.pc) != 0 {
            return 0;
        }
        let cpu = &mut *cpu;
        for (guest, value) in path.reload.into_iter().zip(&mut cpu.spill) {
            if guest != NO_GUEST {
                *value = cpu.x[guest as usize];
            }
        }
        path.resume
    }
}

/// Interprets a whole block, when floating point does not follow the usual rules.
unsafe extern "sysv64" fn interpret_many(cpu: *mut Cpu, mem: *mut Memory, count: u64) {
    // SAFETY: as above.
    let (cpu, mem) = unsafe { (&mut *cpu, &mut *mem) };
    cpu.stop = interp::run(cpu, mem, count);
}
