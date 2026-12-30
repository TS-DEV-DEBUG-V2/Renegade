// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/interleaved.rs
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

//! Fast paths for loads and stores that take groups of two to four values apart, like the colors of a pixel.

use super::asm::{RAX, RBX};
use super::emit::{v, Block};
use super::structures::Step;
use super::vector::{bit, bits, reg};

impl Block {
    /// LD2 to LD4 and ST2 to ST4. `false` if there is no fast path.
    ///
    /// Loading again after a fault gives the same registers, so they may be written one lane at a time.
    pub(super) fn interleaved(&mut self, w: u32, pc: u64) -> bool {
        let (rt, rn, rm, full, load) = (reg(w, 0), reg(w, 5), reg(w, 16), bit(w, 30), bit(w, 22));
        let q = full as u32;
        // The number of registers, the size of a lane, and the lanes.
        let (count, size, lanes, whole) = if w & 0xbf20_0000 == 0x0c00_0000 {
            let count = match bits(w, 12, 4) {
                0b0000 => 4,
                0b0100 => 3,
                0b1000 => 2,
                _ => return false,
            };
            let size = bits(w, 10, 2);
            if size == 3 && !full {
                return false;
            }
            (count, size, 0..(8 << q) >> size, true)
        } else if w & 0xbf00_0000 == 0x0d00_0000 {
            let (op, s, low) = (bits(w, 13, 3), bits(w, 12, 1), bits(w, 10, 2));
            let count = ((op & 1) << 1 | bits(w, 21, 1)) + 1;
            let (size, index) = match (op >> 1, low) {
                (0, _) => (0, q << 3 | s << 2 | low),
                (1, 0 | 2) => (1, q << 2 | s << 1 | low >> 1),
                (2, 0) => (2, q << 1 | s),
                (2, 1) if s == 0 => (3, q),
                _ => return false,
            };
            if count == 1 {
                return false;
            }
            (count, size, index..index + 1, false)
        } else {
            return false;
        };
        let bytes = ((lanes.len() as u32 * count) << size) as i32;
        let step = match (bit(w, 23), rm) {
            (false, 0) => Step::None,
            (false, _) => return false,
            (true, 31) => Step::Bytes(bytes),
            _ => Step::Register(rm),
        };
        self.access(w, pc, rn, bytes, step, |b, (base, index), sites| {
            let kind = crate::decode::Kind::Int;
            let mut offset = 0;
            for lane in lanes {
                for i in 0..count {
                    let place = v((rt + i as u8) % 32) + (lane << size) as i32;
                    let at = (base, index, 0, offset);
                    offset += 1 << size;
                    if load {
                        sites.push(b.a.here());
                        b.load_int(size as u8, kind, RAX, at);
                        if size == 1 {
                            b.a.byte(0x66);
                        }
                        b.a.rm(size == 3, if size == 0 { &[0x88] } else { &[0x89] }, RAX, RBX, place);
                    } else {
                        let load: &[u8] = [&[0x0f, 0xb6][..], &[0x0f, 0xb7], &[0x8b], &[0x8b]][size as usize];
                        b.a.rm(size == 3, load, RAX, RBX, place);
                        sites.push(b.a.here());
                        b.store_int(size as u8, RAX, at);
                    }
                }
            }
            if load && whole && !full {
                b.a.mov_imm(RAX, 0);
                (0..count as u8).for_each(|i| b.a.store(RBX, v((rt + i) % 32) + 8, RAX));
            }
        });
        true
    }
}
