// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/shared.rs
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

//! Compiled code that several cores run at once.
//!
//! Code is only ever added, by one core at a time, so the others just go on. When all of it has to go, because the guest
//! changed its code or the arena is full, the cores have to be out of it first. They hold a gate open while they are in.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard};

use super::arena::Arena;
use super::grown::Grown;
use super::small::place_shift;
use super::{cache, emit, fault, vector, Blocks, Common, Enter, SlowPath};
use crate::mem::Memory;

/// What only one core at a time looks at.
pub(super) struct Code {
    pub arena: Arena,
    pub blocks: Blocks,
    pub features: vector::Features,
    /// Whether the code uses the memory window.
    pub direct: bool,
    /// Accesses to the window that may fault.
    pub sites: Arc<fault::Sites>,
    pub slow_paths: Arc<Grown<SlowPath>>,
    pub leave: u64,
    pub slow: u64,
    pub interpret: u64,
    pub interpret_many: u64,
    pub cache: Option<cache::Cache>,
    /// Bytes of the arena taken by the entry code, which outlives the blocks.
    pub fixed: usize,
}

/// What looking for a block found.
pub(super) enum Found {
    At(u64),
    /// There is no code that the guest can read.
    Nothing,
    /// There is no room for more, so everything has to go.
    Full,
}

impl Code {
    /// Only while no core runs any of it.
    pub fn clear(&mut self) {
        self.arena.truncate(self.fixed);
        self.blocks.clear();
        // SAFETY: that nobody runs any code also means that nobody reads these.
        unsafe {
            self.sites.clear();
            self.slow_paths.clear();
        }
    }

    pub fn find(&mut self, mem: &Memory, pc: u64, is_32: bool) -> Found {
        match self.blocks.get(&pc) {
            Some(&at) => Found::At(at),
            None => self.compile(mem, pc, is_32),
        }
    }

    fn compile(&mut self, mem: &Memory, pc: u64, is_32: bool) -> Found {
        #[cfg(feature = "profile")]
        super::profile::BLOCKS.fetch_add(1, Ordering::Relaxed);
        let steps = emit::fetch(mem, pc, is_32);
        if steps.is_empty() {
            return Found::Nothing;
        }
        let at = self.arena.next();
        let common = Common {
            leave: self.leave,
            slow: self.slow,
            slow_paths: self.slow_paths.len(),
            interpret: self.interpret,
            interpret_many: self.interpret_many,
            features: self.features,
            direct: self.direct,
            place_shift: place_shift(is_32),
        };
        let wanted = |pc| emit::flags_wanted(mem, pc, is_32);
        let block = emit::block(&steps, pc, at, common, &self.blocks, &wanted);
        if !self.arena.push(&block.code) {
            return Found::Full;
        }
        // SAFETY: whoever is here has the lock around this.
        unsafe {
            block.sites.into_iter().for_each(|site| self.sites.push(site));
            block.slow_paths.into_iter().for_each(|path| self.slow_paths.push(path));
        }
        self.blocks.insert(pc, at);
        Found::At(at)
    }
}

pub(super) struct SharedCode {
    /// Open for reading while a core runs compiled code.
    gate: RwLock<()>,
    code: Mutex<Code>,
    /// Goes up when everything is thrown away.
    generation: AtomicU64,
    /// The guest code that all of it belongs to.
    version: AtomicU64,
    direct: AtomicBool,
    pub enter: Enter,
    pub sites: Arc<fault::Sites>,
    pub slow_paths: Arc<Grown<SlowPath>>,
}

impl SharedCode {
    pub fn new(code: Code, enter: Enter) -> SharedCode {
        SharedCode {
            gate: RwLock::new(()),
            generation: AtomicU64::new(1),
            // No code at all belongs to any version.
            version: AtomicU64::new(u64::MAX),
            direct: AtomicBool::new(false),
            enter,
            sites: code.sites.clone(),
            slow_paths: code.slow_paths.clone(),
            code: Mutex::new(code),
        }
    }

    pub fn code(&self) -> MutexGuard<'_, Code> {
        self.code.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(&self) -> RwLockReadGuard<'_, ()> {
        self.gate.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn fits(&self, mem: &Memory) -> bool {
        self.version() == mem.code_version() && self.direct.load(Ordering::Relaxed) == mem.window().is_some()
    }

    /// Throws away what no longer fits. The caller must not hold the gate.
    pub fn renew(&self, mem: &Memory) {
        let _closed = self.gate.write().unwrap_or_else(PoisonError::into_inner);
        if self.fits(mem) {
            // Another core was here first.
            return;
        }
        let mut code = self.code();
        code.clear();
        code.direct = mem.window().is_some();
        self.direct.store(code.direct, Ordering::Relaxed);
        self.version.store(mem.code_version(), Ordering::Release);
        self.generation.fetch_add(1, Ordering::Release);
        code.restore(mem);
    }

    /// Makes room, if nobody else did since that generation. The caller must not hold the gate.
    pub fn empty(&self, generation: u64) {
        let _closed = self.gate.write().unwrap_or_else(PoisonError::into_inner);
        if self.generation() == generation {
            renegadelog::debug!(Cpu, "There is no room for more compiled code, so it starts again");
            self.code().clear();
            self.generation.fetch_add(1, Ordering::Release);
        }
    }
}
