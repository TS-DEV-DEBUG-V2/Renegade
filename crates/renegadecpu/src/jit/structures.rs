// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/structures.rs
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

//! Fast paths for memory that is larger than a register: several vectors at once, single lanes, and clearing lines.

use super::asm::{Alu, RAX, RBX, RCX};
use super::emit::{v, Block, Cold, HostFlags};
use super::vector::{bit, bits, reg, NONE, P66, PF3};

/// The host registers that make an address.
pub(super) type Place = (u8, u8);

/// What is added to the address register afterwards.
pub(super) enum Step {
    None,
    Bytes(i32),
    Register(u8),
}

impl Block {
    /// Loads and stores of vectors. `false` if there is no fast path.
    pub(super) fn structures(&mut self, w: u32, pc: u64) -> bool {
        let (rt, rn, rm, full, load) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30), bit(w, 22));
        let step = |bytes: i32| match (bit(w, 23), rm) {
            (false, _) => Step::None,
            (true, 31) => Step::Bytes(bytes),
            _ => Step::Register(rm),
        };
        if w & 0xbf20_0000 == 0x0c00_0000 {
            // Registers one after the other. The other forms take their lanes apart.
            let count = match bits(w, 12, 4) {
                0b0111 => 1,
                0b1010 => 2,
                0b0110 => 3,
                0b0010 => 4,
                _ => return false,
            };
            if !bit(w, 23) && rm != 0 {
                return false;
            }
            let each = if full { 16 } else { 8 };
            let guest = |i: u8| (rt + i) % 32;
            self.access(w, pc, rn, count as i32 * each, step(count as i32 * each), |b, (base, index), sites| {
                if !load {
                    (0..count).for_each(|i| b.load_vec(i, guest(i), full));
                }
                for i in 0..count {
                    let at = (base, index, 0, i as i32 * each);
                    sites.push(b.a.here());
                    match (full, load) {
                        (true, true) => b.a.rx(false, &[0x0f, 0x10], i, at),
                        (true, false) => b.a.rx(false, &[0x0f, 0x11], i, at),
                        (false, true) => b.a.sse_index(PF3, &[0x0f, 0x7e], i, at),
                        (false, false) => b.a.sse_index(P66, &[0x0f, 0xd6], i, at),
                    }
                }
                if load {
                    // Halves already have zeros above.
                    (0..count).for_each(|i| b.a.sse_mem(NONE, false, &[0x0f, 0x11], i, RBX, v(guest(i))));
                }
            });
            return true;
        }
        if w & 0xbf20_0000 != 0x0d00_0000 || bit(w, 21) || !bit(w, 23) && rm != 0 {
            return false;
        }
        // One lane of one register, or the same in all of them.
        let (op, s, low) = (bits(w, 13, 3), bits(w, 12, 1), bits(w, 10, 2));
        let q = full as u32;
        let (size, index) = match (op, low) {
            (0, _) => (0, q << 3 | s << 2 | low),
            (2, 0 | 2) => (1, q << 2 | s << 1 | low >> 1),
            (4, 0) => (2, q << 1 | s),
            (4, 1) if s == 0 => (3, q),
            (6, _) if load && s == 0 => (low as u8, 0),
            _ => return false,
        };
        let is_everywhere = op == 6;
        let bytes = 1 << size;
        let lane = v(rt) + ((index as i32) << size);
        self.access(w, pc, rn, bytes, step(bytes), |b, (base, index), sites| {
            let at = (base, index, 0, 0);
            let kind = crate::decode::Kind::Int;
            if load {
                sites.push(b.a.here());
                b.load_int(size, kind, RAX, at);
                if is_everywhere {
                    if size < 3 {
                        b.a.mov_imm(RCX, [0x0101_0101_0101_0101, 0x0001_0001_0001_0001, 0x1_0000_0001][size as usize]);
                        b.a.rr(true, &[0x0f, 0xaf], RAX, RCX);
                    }
                    b.a.store(RBX, v(rt), RAX);
                    if !full {
                        b.a.mov_imm(RAX, 0);
                    }
                    b.a.store(RBX, v(rt) + 8, RAX);
                } else {
                    if size == 1 {
                        b.a.byte(P66);
                    }
                    b.a.rm(size == 3, if size == 0 { &[0x88] } else { &[0x89] }, RAX, RBX, lane);
                }
            } else {
                let load: &[u8] = [&[0x0f, 0xb6][..], &[0x0f, 0xb7], &[0x8b], &[0x8b]][size as usize];
                b.a.rm(size == 3, load, RAX, RBX, lane);
                sites.push(b.a.here());
                b.store_int(size, RAX, at);
            }
        });
        true
    }

    /// Clears a line of the cache, which is how large pieces of memory are cleared.
    pub(super) fn clear_line(&mut self, rt: u8, word: u32, pc: u64) -> bool {
        const LINE: i32 = 64;
        if !self.common.direct || rt == 31 {
            return false;
        }
        self.get(RAX, rt, false);
        let near = self.near[rt as usize];
        self.a.alu_imm(true, Alu::And, RAX, -LINE);
        let ((base, index), jumps) = self.window_address(false, LINE);
        let save = self.cached(true);
        self.near[rt as usize] = near;
        self.zero(0);
        let mut sites = Vec::new();
        for i in 0..LINE / 16 {
            sites.push(self.a.here());
            self.a.rx(false, &[0x0f, 0x11], 0, (base, index, 0, i * 16));
        }
        let (resume, reload) = (self.a.here(), self.cached(false));
        self.cold.push(Cold { jumps, sites, save, reload, word, pc, resume, warm: self.warm.all() });
        self.flags = HostFlags::Unknown;
        true
    }

    /// Checks an address, and then lets `body` use it. It notes the places that may fault, and may only change the
    /// guest's registers after the last of them.
    pub(super) fn access(
        &mut self,
        word: u32,
        pc: u64,
        rn: u8,
        bytes: i32,
        step: Step,
        body: impl FnOnce(&mut Block, Place, &mut Vec<u64>),
    ) {
        // Registers are found before the first jump, so that both paths agree on them.
        let base = self.host(rn, true);
        let by = match step {
            Step::Register(rm) => Some(self.host(rm, true)),
            _ => None,
        };
        self.a.mov(true, RAX, base);
        let is_load = bit(word, 22);
        let (at, jumps) = if self.common.direct { self.window_address(true, bytes) } else { self.walk(is_load, bytes) };
        let save = self.cached(true);
        let mut sites = Vec::new();
        // What the address is made of may be needed by the body.
        debug_assert!(!matches!(at.1, RAX) && !matches!(at.0, RAX));
        body(self, at, &mut sites);
        if !self.common.direct {
            sites.clear();
        }
        match (step, by) {
            (Step::Bytes(bytes), _) => self.a.alu_imm(true, Alu::Add, base, bytes),
            (_, Some(by)) => self.a.alu(true, Alu::Add, base, by),
            _ => {}
        }
        if bit(word, 23) {
            self.mark_dirty(rn);
        }
        let (resume, reload) = (self.a.here(), self.cached(false));
        self.cold.push(Cold { jumps, sites, save, reload, word, pc, resume, warm: self.warm.all() });
        self.flags = HostFlags::Unknown;
    }
}
