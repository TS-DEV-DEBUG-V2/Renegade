// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/rare.rs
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

//! Instructions that few programs have: predicates and flags as numbers, and questions about the pixel.

use super::{bit, bits, inverted, joint, Action, Sampling, Shape, Stage, Translator, TRUE, ZERO};

/// How many predicates can be written.
const PREDICATES: u32 = 7;

impl Translator<'_> {
    /// `None` if it is not one of these.
    pub(super) fn rare_operation(&mut self, w: u64, top: u32) -> Option<()> {
        let (dst, a) = (bits(w, 0, 8), bits(w, 8, 8));
        match top {
            // A shifted number and an immediate of 32 bits.
            0x1400..=0x17ff => {
                let x = self.reg(a);
                self.set(dst, &format!("(({x} << {}u) + {:#x}u)", bits(w, 53, 5), bits(w, 20, 32)));
                self.flags_of(bit(w, 52), &super::value_of(dst));
            }
            // Two predicates, or the flags, joined with another predicate into a register.
            0x5088..=0x508f => {
                let (x, y) = (self.predicate(bits(w, 12, 3), bit(w, 15)), self.predicate(bits(w, 29, 3), bit(w, 32)));
                self.set_compared(w, &format!("({x} {} {y})", joint(bits(w, 24, 2))), bit(w, 44));
            }
            0x5098..=0x509f => {
                let compared = self.flags(bits(w, 8, 4));
                self.set_compared(w, &compared, bit(w, 44));
            }
            // All predicates or flags as bits of a number, and back.
            0x5ce8..=0x5cef | 0x4ce8..=0x4cef | 0x38e8..=0x38ef | 0x39e8..=0x39ef => {
                let (x, mask, from) = (self.reg(a), self.second_integer(w), bits(w, 41, 2) * 8);
                let all = if bit(w, 40) {
                    self.out.flags = true;
                    "(u32(none) | u32(negative) << 1u | u32(carry) << 2u)".to_string()
                } else {
                    let each: Vec<_> = (0..PREDICATES).map(|p| format!("u32({}) << {p}u", self.predicate(p, false))).collect();
                    format!("({})", each.join(" | "))
                };
                self.emit(format_args!("{{ let mask = ({mask} & 255u) << {from}u;"));
                self.set(dst, &format!("({x} & {} | ({all} << {from}u) & mask)", inverted("mask".into(), true)));
                self.emit(format_args!("}}"));
            }
            0x5cf0..=0x5cf7 | 0x4cf0..=0x4cf7 | 0x38f0..=0x38f7 | 0x39f0..=0x39f7 => {
                let (x, mask, from) = (self.reg(a), self.second_integer(w), bits(w, 41, 2) * 8);
                self.emit(format_args!("{{ let all = {x} >> {from}u; let mask = {mask};"));
                let names: Vec<String> = if bit(w, 40) {
                    self.out.flags = true;
                    ["none", "negative", "carry"].map(String::from).to_vec()
                } else {
                    (0..PREDICATES).map(|p| self.predicate(p, false)).collect()
                };
                for (i, name) in names.iter().enumerate() {
                    self.emit(format_args!("{name} = select({name}, (all >> {i}u & 1u) != 0u, (mask >> {i}u & 1u) != 0u);"));
                }
                self.emit(format_args!("}}"));
            }
            // Whether something holds everywhere, somewhere, or is the same. Each thread is a group of its own.
            0x50d8..=0x50df => {
                const SAME: u32 = 2;
                let x = self.predicate(bits(w, 39, 3), bit(w, 42));
                self.emit(format_args!("{{ let c = {x};"));
                self.set(dst, "u32(c)");
                if bits(w, 45, 3) as u8 != TRUE {
                    let p = self.predicate(bits(w, 45, 3), false);
                    let value = if bits(w, 48, 2) == SAME { "true" } else { "c" };
                    self.emit(format_args!("{p} = {value};"));
                }
                self.emit(format_args!("}}"));
            }
            0x50e0..=0x50e7 => {}
            // The value of another thread of the group, and whether there is such a thread. The only one is this one.
            0xef10..=0xef17 if self.stage == Stage::Compute => {
                let other = if bit(w, 28) { format!("{}u", bits(w, 20, 5)) } else { self.reg(bits(w, 20, 8)) };
                let x = self.reg(bits(w, 8, 8));
                if bits(w, 48, 3) as u8 != TRUE {
                    let p = self.predicate(bits(w, 48, 3), false);
                    self.emit(format_args!("{p} = {other} == 0u;"));
                }
                self.set(dst, &x);
            }
            // A constant of 8 or 16 bits: without and with a sign.
            0xef90..=0xef97 if bits(w, 44, 2) == 0 && bits(w, 48, 3) < 4 => {
                let (from, buffer, kind) = ((bits(w, 20, 16) << 16) as i32 >> 16, bits(w, 36, 5), bits(w, 48, 3));
                self.out.constants.insert(buffer, 0x1_0000);
                let (x, c, size) = (self.reg(a), self.prefix('c'), 8 << (kind >> 1));
                self.emit(format_args!("{{ let at = {x} + {:#x}u;", from as u32));
                self.emit(format_args!("let v = {c}{buffer}[at / 16u % 4096u][at / 4u % 4u] >> (at % 4u * 8u);"));
                let v = if kind & 1 != 0 { "bitcast<i32>(v)" } else { "v" };
                self.set(dst, &format!("u32(extractBits({v}, 0u, {size}u))"));
                self.emit(format_args!("}}"));
            }
            // About the samples of a pixel, of which there is one: how many, which are covered, and which one this is.
            0xefe8..=0xefef if self.stage == Stage::Fragment => {
                let value = if bits(w, 31, 3) < 3 { "1u" } else { "0u" };
                self.set(dst, value);
                if bits(w, 45, 3) as u8 != TRUE {
                    let p = self.predicate(bits(w, 45, 3), false);
                    self.emit(format_args!("{p} = true;"));
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// The level that a texture would be sampled at, in parts of 256.
    pub(super) fn level_of(&mut self, w: u64, by_register: bool) -> Option<()> {
        const FLAT: u32 = 2;
        let (dst, a) = (bits(w, 0, 8), bits(w, 8, 8));
        let wanted: Vec<u32> = (0..4).filter(|c| bit(w, 31 + c)).collect();
        // Only fragments have neighbors.
        if self.stage != Stage::Fragment || bits(w, 28, 3) != FLAT {
            (0..wanted.len() as u32).for_each(|i| self.set(dst + i, "0u"));
            return Some(());
        }
        let handle = self.handle(w, by_register.then_some(bits(w, 20, 8)))?;
        let known = self.out.textures.iter().find(|t| t.handle == handle).map(|t| (t.shape, t.sampling));
        let (shape, sampling) = known.unwrap_or((Shape::Flat, Sampling::None));
        let size = self.sample(handle, shape, sampling, Action::Size, false);
        let (x, y) = (self.float(a), self.float(if a as u8 == ZERO { a } else { a + 1 }));
        self.emit(format_args!("{{ let place = vec2f({x}, {y}) * vec2f({size}(0u).xy);"));
        self.emit(format_args!("let dx = dpdx(place); let dy = dpdy(place);"));
        self.emit(format_args!("let level = 0.5 * log2(max(max(dot(dx, dx), dot(dy, dy)), 1e-20));"));
        for (i, component) in wanted.into_iter().enumerate() {
            // The one that is used, and the one that was worked out, which can be below zero.
            let value = match component {
                0 => "u32(clamp(level, 0.0, 255.0) * 256.0)",
                1 => "(u32(i32(clamp(level, -127.0, 127.0) * 256.0)) & 0xffffu)",
                _ => "0u",
            };
            self.set(dst + i as u32, value);
        }
        self.emit(format_args!("}}"));
        Some(())
    }
}
