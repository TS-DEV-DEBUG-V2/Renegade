// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/asm.rs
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

//! A small x86-64 assembler. Every instruction carries a REX prefix, which keeps byte registers uniform.

pub const RAX: u8 = 0;
pub const RCX: u8 = 1;
pub const RDX: u8 = 2;
pub const RBX: u8 = 3;
pub const RSP: u8 = 4;
pub const RBP: u8 = 5;
pub const RSI: u8 = 6;
pub const RDI: u8 = 7;
pub const R12: u8 = 12;
pub const R13: u8 = 13;

/// Condition codes, as in `jcc`. Flipping bit 0 inverts them.
pub mod cc {
    pub const O: u8 = 0;
    pub const B: u8 = 2;
    pub const AE: u8 = 3;
    pub const E: u8 = 4;
    pub const NE: u8 = 5;
    pub const A: u8 = 7;
    pub const S: u8 = 8;
    pub const P: u8 = 10;
    pub const GE: u8 = 13;
    pub const G: u8 = 15;
}

/// The /digit of the immediate arithmetic group. `n * 8 + 1` is the register form.
#[derive(Clone, Copy)]
pub enum Alu { Add = 0, Or = 1, Adc = 2, And = 4, Sub = 5, Xor = 6, Cmp = 7 }

pub struct Asm {
    pub code: Vec<u8>,
    /// Address the code will run at.
    pub base: u64,
}

/// A forward jump whose target is not known yet.
#[derive(Clone, Copy)]
pub struct Jump(usize);

impl Asm {
    pub fn new(base: u64) -> Asm {
        Asm { code: Vec::with_capacity(4096), base }
    }

    pub fn here(&self) -> u64 {
        self.base + self.code.len() as u64
    }

    pub fn byte(&mut self, b: u8) {
        self.code.push(b);
    }

    fn imm32(&mut self, v: i32) {
        self.code.extend_from_slice(&v.to_le_bytes());
    }

    fn rex(&mut self, wide: bool, reg: u8, index: u8, base: u8) {
        self.byte(0x40 | (wide as u8) << 3 | (reg >> 3) << 2 | (index >> 3) << 1 | base >> 3);
    }

    /// Register to register: `reg` is the ModRM reg field, `rm` the other one.
    pub fn rr(&mut self, wide: bool, op: &[u8], reg: u8, rm: u8) {
        self.rex(wide, reg, 0, rm);
        self.code.extend_from_slice(op);
        self.byte(0xc0 | (reg & 7) << 3 | rm & 7);
    }

    /// Register and `[base + disp]`.
    pub fn rm(&mut self, wide: bool, op: &[u8], reg: u8, base: u8, disp: i32) {
        self.rex(wide, reg, 0, base);
        self.code.extend_from_slice(op);
        let short = i8::try_from(disp);
        self.byte(if short.is_ok() { 0x40 } else { 0x80 } | (reg & 7) << 3 | base & 7);
        if base & 7 == RSP {
            self.byte(0x24);
        }
        match short {
            Ok(disp) => self.byte(disp as u8),
            Err(_) => self.imm32(disp),
        }
    }

    /// Register and `[base + index << scale + disp]`.
    pub fn rx(&mut self, wide: bool, op: &[u8], reg: u8, (base, index, scale, disp): (u8, u8, u8, i32)) {
        self.rex(wide, reg, index, base);
        self.code.extend_from_slice(op);
        let short = i8::try_from(disp);
        self.byte(if short.is_ok() { 0x44 } else { 0x84 } | (reg & 7) << 3);
        self.byte(scale << 6 | (index & 7) << 3 | base & 7);
        match short {
            Ok(disp) => self.byte(disp as u8),
            Err(_) => self.imm32(disp),
        }
    }

    /// An SSE instruction. Its prefix, if not 0, has to come before the REX one.
    pub fn sse(&mut self, prefix: u8, wide: bool, op: &[u8], reg: u8, rm: u8) {
        if prefix != 0 {
            self.byte(prefix);
        }
        self.rr(wide, op, reg, rm);
    }

    /// An SSE instruction on `[base + disp]`.
    pub fn sse_mem(&mut self, prefix: u8, wide: bool, op: &[u8], reg: u8, base: u8, disp: i32) {
        if prefix != 0 {
            self.byte(prefix);
        }
        self.rm(wide, op, reg, base, disp);
    }

    /// An SSE instruction on `[base + index << scale + disp]`.
    pub fn sse_index(&mut self, prefix: u8, op: &[u8], reg: u8, at: (u8, u8, u8, i32)) {
        self.byte(prefix);
        self.rx(false, op, reg, at);
    }

    /// A 128-bit or scalar FMA instruction on the first eight XMM registers.
    pub fn fma(&mut self, double: bool, op: u8, dst: u8, a: u8, b: u8) {
        self.code.extend_from_slice(&[0xc4, 0xe2, (double as u8) << 7 | (!a & 15) << 3 | 1, op, 0xc0 | dst << 3 | b]);
    }

    pub fn mov(&mut self, wide: bool, dst: u8, src: u8) {
        if dst != src || !wide {
            self.rr(wide, &[0x89], src, dst);
        }
    }

    /// Leaves the flags alone.
    pub fn mov_imm(&mut self, dst: u8, v: u64) {
        if v >> 32 == 0 {
            self.rex(false, 0, 0, dst);
            self.byte(0xb8 | dst & 7);
            self.imm32(v as i32);
        } else if v as i64 == v as i32 as i64 {
            self.rr(true, &[0xc7], 0, dst);
            self.imm32(v as i32);
        } else {
            self.rex(true, 0, 0, dst);
            self.byte(0xb8 | dst & 7);
            self.code.extend_from_slice(&v.to_le_bytes());
        }
    }

    pub fn load(&mut self, dst: u8, base: u8, disp: i32) {
        self.rm(true, &[0x8b], dst, base, disp);
    }

    pub fn store(&mut self, base: u8, disp: i32, src: u8) {
        self.rm(true, &[0x89], src, base, disp);
    }

    pub fn alu(&mut self, wide: bool, op: Alu, dst: u8, src: u8) {
        self.rr(wide, &[op as u8 * 8 + 1], src, dst);
    }

    pub fn alu_imm(&mut self, wide: bool, op: Alu, dst: u8, v: i32) {
        if let Ok(v) = i8::try_from(v) {
            self.rr(wide, &[0x83], op as u8, dst);
            self.byte(v as u8);
        } else {
            self.rr(wide, &[0x81], op as u8, dst);
            self.imm32(v);
        }
    }

    pub fn alu_mem_imm(&mut self, op: Alu, base: u8, disp: i32, v: i32) {
        if let Ok(v) = i8::try_from(v) {
            self.rm(true, &[0x83], op as u8, base, disp);
            self.byte(v as u8);
        } else {
            self.rm(true, &[0x81], op as u8, base, disp);
            self.imm32(v);
        }
    }

    /// `kind` is the /digit: 1 ror, 4 shl, 5 shr, 7 sar.
    pub fn shift_imm(&mut self, wide: bool, kind: u8, dst: u8, amount: u8) {
        if amount != 0 {
            self.rr(wide, &[0xc1], kind, dst);
            self.byte(amount);
        } else if !wide {
            self.mov(false, dst, dst);
        }
    }

    pub fn test(&mut self, wide: bool, a: u8, b: u8) {
        self.rr(wide, &[0x85], b, a);
    }

    pub fn not(&mut self, dst: u8) {
        self.rr(true, &[0xf7], 2, dst);
    }

    pub fn jump(&mut self) -> Jump {
        self.byte(0xe9);
        self.imm32(0);
        Jump(self.code.len())
    }

    pub fn jump_if(&mut self, cond: u8) -> Jump {
        self.code.extend_from_slice(&[0x0f, 0x80 | cond]);
        self.imm32(0);
        Jump(self.code.len())
    }

    /// Makes `jump` land here.
    pub fn land(&mut self, jump: Jump) {
        let rel = (self.code.len() - jump.0) as i32;
        self.code[jump.0 - 4..jump.0].copy_from_slice(&rel.to_le_bytes());
    }

    /// The address of code, given as a distance.
    pub fn address_of(&mut self, dst: u8, target: u64) {
        let rel = target.wrapping_sub(self.here() + 7) as i32;
        self.code.extend_from_slice(&[0x48 | dst >> 3 << 2, 0x8d, 0x05 | (dst & 7) << 3]);
        self.imm32(rel);
    }

    pub fn call(&mut self, target: u64) {
        let rel = target.wrapping_sub(self.here() + 5) as i32;
        self.byte(0xe8);
        self.imm32(rel);
    }

    pub fn jump_to(&mut self, target: u64) {
        let rel = target.wrapping_sub(self.here() + 5) as i32;
        self.byte(0xe9);
        self.imm32(rel);
    }
}
