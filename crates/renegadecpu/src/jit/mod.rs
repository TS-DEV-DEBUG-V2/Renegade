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
mod chained;
mod convert;
mod emit;
mod estimates;
mod fault;
mod grown;
#[cfg(feature = "profile")]
pub mod profile;
mod interleaved;
mod lanes;
mod loops;
mod modes;
mod more;
mod ordered;
mod shared;
mod small;
mod structures;
mod sums;
mod vector;
mod warm;
mod wide;

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use crate::decode::decode;
use crate::interp;
use crate::mem::Memory;
use crate::{Cpu, Stop};
use arena::Arena;
use grown::Grown;
use shared::{Code, Found, SharedCode};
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
type Enter = unsafe extern "sysv64" fn(*mut Cpu, u64, *const u8, *const u8, *const Memory) -> u64;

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
#[derive(Clone, Copy)]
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
    /// Where the bits of an address start that say its place in the table of jumps.
    place_shift: u8,
}

/// The JIT for one core of the guest. The compiled code is the same for all of them.
pub struct Jit {
    shared: Arc<SharedCode>,
    jump_cache: Box<[JumpEntry]>,
    /// What the addresses in there belong to.
    generation: u64,
}

fn empty_jump_cache() -> Box<[JumpEntry]> {
    (0..JUMP_CACHE_LEN).map(JumpEntry::empty).collect()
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
        let code = Code {
            arena,
            blocks: Blocks::default(),
            features: vector::Features::detect(),
            direct: false,
            sites: Arc::new(fault::Sites::new()),
            slow_paths: Arc::new(Grown::new()),
            leave,
            slow,
            interpret,
            interpret_many,
            cache: None,
            fixed,
        };
        // SAFETY: the code just written follows this signature.
        let enter = unsafe { std::mem::transmute::<u64, Enter>(entry) };
        Ok(Jit { shared: Arc::new(SharedCode::new(code, enter)), jump_cache: empty_jump_cache(), generation: 0 })
    }

    /// For another core that runs the same guest at the same time.
    pub fn another(&self) -> Jit {
        Jit { shared: self.shared.clone(), jump_cache: empty_jump_cache(), generation: 0 }
    }

    /// Runs up to `limit` instructions, like `interp::run`.
    pub fn run(&mut self, cpu: &mut Cpu, mem: &Memory, limit: u64) -> Option<Stop> {
        #[cfg(all(feature = "profile", windows))]
        profile::sampler::start();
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

    fn run_blocks(&mut self, cpu: &mut Cpu, mem: &Memory, limit: u64) -> Option<Stop> {
        cpu.budget = limit.min(i64::MAX as u64) as i64;
        cpu.stop = None;
        let mut link = 0;
        let shared = self.shared.clone();
        let mut gate = shared.open();
        loop {
            if !shared.fits(mem) {
                drop(gate);
                shared.renew(mem);
                gate = shared.open();
                continue;
            }
            let generation = shared.generation();
            if self.generation != generation {
                // The jump to patch is gone as well.
                link = 0;
                for (place, entry) in self.jump_cache.iter_mut().enumerate() {
                    *entry = JumpEntry::empty(place);
                }
                self.generation = generation;
            }
            let entry = &mut self.jump_cache[(cpu.pc >> small::place_shift(cpu.is_32)) as usize % JUMP_CACHE_LEN];
            if link != 0 || entry.pc != cpu.pc || entry.code == 0 {
                let mut code = shared.code();
                match code.find(mem, cpu.pc, cpu.is_32) {
                    Found::At(at) => {
                        if link != 0 {
                            code.arena.patch_jump(link, at);
                        }
                        *entry = JumpEntry { pc: cpu.pc, code: at };
                    }
                    // Without a readable instruction, the interpreter reports the fault.
                    Found::Nothing => return interp::run(cpu, mem, cpu.budget as u64),
                    Found::Full => {
                        drop(code);
                        drop(gate);
                        shared.empty(generation);
                        gate = shared.open();
                        continue;
                    }
                }
            }
            let code = entry.code;

            let (read, write) = mem.window().map_or(mem.tables(), |w| (w, std::ptr::null()));
            let pc = cpu.pc;
            let budget = cpu.budget;
            cpu.code_version = shared.version();
            cpu.slow_paths = &*shared.slow_paths as *const _ as u64;
            cpu.jump_cache = self.jump_cache.as_ptr() as u64;
            // SAFETY: `code` is a live block, compiled for exactly this register convention.
            modes::set(cpu.fpcr);
            link = fault::guarded(&shared.sites, || unsafe { (shared.enter)(cpu, code, read, write, mem) });
            modes::set(0);
            if let Some(stop) = cpu.stop.take() {
                return Some(stop);
            }
            if cpu.pc == pc && cpu.budget == budget || cpu.budget == 0 {
                // The next block is longer than what is left.
                return interp::run(cpu, mem, cpu.budget as u64);
            }
        }
    }
}

#[cfg(all(feature = "profile", windows))]
impl Drop for Jit {
    fn drop(&mut self) {
        if let Ok(folder) = std::env::var("RENEGADE_SAMPLES") {
            let code = self.shared.code();
            profile::sampler::save(&folder, code.arena.base(), code.arena.code(), code.blocks.iter());
        }
    }
}

/// Interprets one instruction for compiled code. Nonzero means that the block has to be left.
unsafe extern "sysv64" fn interpret(cpu: *mut Cpu, mem: *const Memory, word: u32, pc: u64) -> u32 {
    // SAFETY: compiled code passes on the pointers `run` was given, and holds no references itself.
    let (cpu, mem) = unsafe { (&mut *cpu, &*mem) };
    cpu.pc = pc;
    #[cfg(feature = "profile")]
    let _timer = profile::Timer::new(word);
    let (inst, fpcr) = (decode(word), cpu.fpcr);
    let done = interp::execute(cpu, mem, inst);
    // The next blocks count on it.
    if cpu.fpcr != fpcr {
        modes::set(cpu.fpcr);
    }
    match done {
        Ok(()) => (mem.code_version() != cpu.code_version) as u32,
        Err(stop) => {
            cpu.stop = Some(stop);
            1
        }
    }
}


/// Runs a slow path. Returns where compiled code goes on, or 0 if the block has to be left.
unsafe extern "sysv64" fn slow_path(cpu: *mut Cpu, mem: *const Memory, number: u32) -> u64 {
    // SAFETY: as above. The list only gets longer while compiled code runs, and the number comes from the block.
    unsafe {
        let Some(path) = (*((*cpu).slow_paths as *const Grown<SlowPath>)).get(number as usize) else { unreachable!() };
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
unsafe extern "sysv64" fn interpret_many(cpu: *mut Cpu, mem: *const Memory, count: u64) {
    // SAFETY: as above.
    let (cpu, mem) = unsafe { (&mut *cpu, &*mem) };
    cpu.stop = interp::run(cpu, mem, count);
}
