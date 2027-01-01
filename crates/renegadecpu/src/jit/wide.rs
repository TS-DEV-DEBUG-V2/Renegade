// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/wide.rs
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

//! Exclusive stores of 16 bytes. Games keep lists with them that several cores change, hundreds of thousands of times a
//! second.

use super::asm::{cc, Alu, RAX, RBX, RCX, RDX, RSI, R12};
use super::emit::{Block, Cold, HostFlags, EXCLUSIVE_AT, EXCLUSIVE_BYTES, EXCLUSIVE_VALUE};
use super::ordered::LOCK;
use super::vector::P66;
use crate::decode::Inst;

const KEPT_RBX: u8 = 2;
const KEPT_RSI: u8 = 1;

impl Block {
    /// `false` if it is something else.
    pub(super) fn exclusive_pair(&mut self, inst: &Inst, word: u32, pc: u64) -> bool {
        let Inst::StoreExclusive { size: 3, pair: true, rs, rt, rt2, rn } = *inst else { return false };
        if !self.common.direct || [rt, rt2, rn, 31].contains(&rs) {
            return false;
        }
        let base = self.host(rn, true);
        let sources = [rt, rt2].map(|r| (r != 31).then(|| self.host(r, true)));
        let status = self.host(rs, false);
        self.a.mov(true, RAX, base);
        let (_, mut jumps) = self.window_address(false, 16);
        let save = self.cached(true);
        self.a.rm(true, &[0x3b], base, RBX, EXCLUSIVE_AT);
        let mut lost = vec![self.a.jump_if(cc::NE)];
        self.a.alu_mem_imm(Alu::Cmp, RBX, EXCLUSIVE_BYTES, 16);
        lost.push(self.a.jump_if(cc::NE));
        for (to, source) in [RAX, RCX].into_iter().zip(sources) {
            match source {
                Some(source) => self.a.mov(true, to, source),
                None => self.a.mov_imm(to, 0),
            }
        }
        // The host compares RDX:RAX and writes RCX:RBX, so the address has to be somewhere else, and RBX has to come back.
        self.a.sse(P66, true, &[0x0f, 0x6e], 0, RAX);
        self.a.sse(P66, true, &[0x0f, 0x6e], KEPT_RBX, RBX);
        self.a.sse(P66, true, &[0x0f, 0x6e], KEPT_RSI, RSI);
        self.a.rx(true, &[0x8d], RSI, (R12, RDX, 0, 0));
        self.a.load(RAX, RBX, EXCLUSIVE_VALUE);
        self.a.load(RDX, RBX, EXCLUSIVE_VALUE + 8);
        self.a.sse(P66, true, &[0x0f, 0x7e], 0, RBX);
        let site = self.a.here();
        self.a.byte(LOCK);
        self.a.rm(true, &[0x0f, 0xc7], 1, RSI, 0);
        self.bring_back();
        lost.push(self.a.jump_if(cc::NE));
        self.a.mov_imm(status, 0);
        let done = self.a.jump();
        // A fault goes on here, and then to the slow path like the others.
        self.sites.push((site, self.a.here()));
        self.bring_back();
        jumps.push(self.a.jump());
        for jump in lost {
            self.a.land(jump);
        }
        self.a.mov_imm(status, 1);
        self.a.land(done);
        self.store_const(EXCLUSIVE_BYTES, 0);
        self.mark_dirty(rs);
        let (resume, reload) = (self.a.here(), self.cached(false));
        self.cold.push(Cold { jumps, sites: Vec::new(), save, reload, word, pc, resume, warm: self.warm.all() });
        self.flags = HostFlags::Unknown;
        true
    }

    /// Leaves the flags alone.
    fn bring_back(&mut self) {
        self.a.sse(P66, true, &[0x0f, 0x7e], KEPT_RBX, RBX);
        self.a.sse(P66, true, &[0x0f, 0x7e], KEPT_RSI, RSI);
    }
}
