// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/lib.rs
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

//! Guest memory and ARM64 execution.

pub mod arm32;
pub mod decode;
mod float;
mod host;
pub mod interp;
#[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
pub mod jit;
pub mod mem;

/// Register 31 is SP or the zero register, depending on the instruction.
pub const SP: usize = 31;

/// Why execution stopped. PC is at the instruction, except after `Svc`, where it is past it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    Svc(u16),
    Break(u16),
    Fault(mem::Fault),
    /// An instruction Renegade does not implement, or one that does not exist.
    Undefined(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Flags {
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
}

impl Flags {
    pub fn from_nzcv(bits: u32) -> Flags {
        Flags { n: bits & 8 != 0, z: bits & 4 != 0, c: bits & 2 != 0, v: bits & 1 != 0 }
    }

    pub fn nzcv(self) -> u32 {
        (self.n as u32) << 3 | (self.z as u32) << 2 | (self.c as u32) << 1 | self.v as u32
    }

    pub fn holds(self, cond: u8) -> bool {
        let result = match cond >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => return true,
        };
        result != (cond & 1 != 0)
    }
}

/// The last exclusive load.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(C)]
pub struct Exclusive {
    pub at: u64,
    /// In bytes. 0 if there is none.
    pub bytes: u64,
    pub value: u128,
}

/// Guest thread state.
#[derive(Clone, Debug)]
#[repr(C)]
pub struct Cpu {
    /// X0 to X30, then SP.
    pub x: [u64; 32],
    pub pc: u64,
    pub flags: Flags,
    pub fpcr: u32,
    pub fpsr: u32,
    pub v: [u128; 32],
    pub tpidr: u64,
    pub tpidrro: u64,
    /// Whether it runs 32-bit code. `pc` is then as `arm32` has it.
    pub is_32: bool,
    /// What 32-bit code calls the GE flags: one for each byte of a register.
    pub bytes: u8,
    /// The kernel clears it on a thread switch.
    pub exclusive: Exclusive,
    /// Reads the 19.2 MHz system counter.
    pub counter: fn() -> u64,
    /// Instructions the JIT may still run.
    pub(crate) budget: i64,
    /// Set by JIT helpers when the guest has to stop.
    pub(crate) stop: Option<Stop>,
    /// Host registers of compiled code while a slow path runs.
    pub(crate) spill: [u64; 9],
    /// Address of the JIT's list of slow paths.
    pub(crate) slow_paths: u64,
    /// Address of its table of places that indirect jumps went to.
    pub(crate) jump_cache: u64,
    /// What the guest's code was like when the compiled code was made.
    pub(crate) code_version: u64,
}

impl Cpu {
    pub fn new(counter: fn() -> u64) -> Cpu {
        Cpu {
            x: [0; 32],
            pc: 0,
            flags: Flags::default(),
            fpcr: 0,
            fpsr: 0,
            v: [0; 32],
            tpidr: 0,
            tpidrro: 0,
            is_32: false,
            bytes: 0,
            exclusive: Exclusive::default(),
            counter,
            budget: 0,
            stop: None,
            spill: [0; 9],
            slow_paths: 0,
            jump_cache: 0,
            code_version: 0,
        }
    }

    /// Where the guest is.
    pub fn guest_pc(&self) -> u64 {
        if self.is_32 { arm32::address(self.pc) as u64 } else { self.pc }
    }
}
