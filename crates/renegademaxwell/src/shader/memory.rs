// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/memory.rs
//   Part of: renegademaxwell - the guest's GPU: command engines, textures and shader translation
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

//! Memory that programs reach by address: storage buffers, which all stages share, and what a compute group shares.
//! Programs calculate whole addresses, so each access looks for the buffer that the address is in.

use super::*;

/// What a program does with one sort of memory.
#[derive(Clone, Default, Debug)]
pub(super) struct Accesses {
    pub loads: bool,
    pub stores: bool,
    pub atomics: BTreeSet<&'static str>,
    /// Whether any access to this memory is atomic, and all have to go with that.
    pub with_atomics: bool,
}

impl Accesses {
    pub fn is_used(&self) -> bool {
        self.loads || self.writes()
    }

    pub fn writes(&self) -> bool {
        self.stores || !self.atomics.is_empty()
    }

    /// The type of a word of it.
    pub fn word(&self) -> &'static str {
        if self.atomics.is_empty() { "u32" } else { "atomic<u32>" }
    }
}

/// A variable with some words, where it starts, and how many bytes it has.
pub(super) struct Region {
    pub words: String,
    pub start: String,
    pub size: String,
}

/// Whether the driver can have put the address of a storage buffer there.
pub(super) fn is_start((buffer, word): (u32, u32)) -> bool {
    (buffer == 0 || buffer >= 14) && word % 4 == 0
}

/// How the functions for a buffer start whose address is known.
pub(super) fn rooted(name: &str, (buffer, word): (u32, u32)) -> String {
    format!("{name}{buffer}_{word}")
}

/// The functions for one sort of memory, whose names start with `name`.
pub(super) fn functions(name: &str, regions: &[Region], accesses: &Accesses) -> String {
    let mut w = String::new();
    let mut function = |signature: String, end: &str, body: &dyn Fn(&str) -> String| {
        writeln!(w, "fn {name}_{signature} {{").unwrap();
        for region in regions {
            let place = format!("{}[place / 4u]", region.words);
            let (start, size) = (&region.start, &region.size);
            writeln!(w, "{{ let place = at - {start}; if (place < {size}) {{ {} }} }}", body(&place)).unwrap();
        }
        writeln!(w, "{end}\n}}").unwrap();
    };
    let is_atomic = accesses.with_atomics || !accesses.atomics.is_empty();
    if accesses.loads || accesses.stores {
        let load = |place: &str| if is_atomic { format!("return atomicLoad(&{place});") } else { format!("return {place};") };
        function("load(at: u32) -> u32".into(), "return 0u;", &load);
    }
    if accesses.stores {
        let store = |place: &str| {
            if is_atomic { format!("atomicStore(&{place}, v); return;") } else { format!("{place} = v; return;") }
        };
        function("store(at: u32, v: u32)".into(), "", &store);
    }
    for &operation in &accesses.atomics {
        // What the host does not have is tried until nobody came in between.
        let retry = |new: &str| {
            let new = new.to_string();
            move |place: &str| {
                format!(
                    "var old = atomicLoad(&{place}); loop {{ let done = atomicCompareExchangeWeak(&{place}, old, {new}); \
                     if (done.exchanged) {{ return old; }} old = done.old_value; }}"
                )
            }
        };
        let own = |what: &'static str| move |place: &str| format!("return {what}(&{place}, v);");
        let body: Box<dyn Fn(&str) -> String> = match operation {
            "add" => Box::new(own("atomicAdd")),
            "min" => Box::new(own("atomicMin")),
            "max" => Box::new(own("atomicMax")),
            "and" => Box::new(own("atomicAnd")),
            "or" => Box::new(own("atomicOr")),
            "xor" => Box::new(own("atomicXor")),
            "exchange" => Box::new(own("atomicExchange")),
            "smin" => Box::new(retry("u32(min(bitcast<i32>(old), bitcast<i32>(v)))")),
            "smax" => Box::new(retry("u32(max(bitcast<i32>(old), bitcast<i32>(v)))")),
            "increment" => Box::new(retry("select(old + 1u, 0u, old >= v)")),
            "decrement" => Box::new(retry("select(old - 1u, v, old == 0u || old > v)")),
            "fadd" => Box::new(retry("bitcast<u32>(bitcast<f32>(old) + bitcast<f32>(v))")),
            _ => Box::new(retry("select(old, v, old == c)")),
        };
        function(format!("{operation}(at: u32, v: u32, c: u32) -> u32"), "return 0u;", &*body);
    }
    w
}

impl Shader {
    /// Buffers and words where programs find the addresses and sizes of storage buffers. The driver puts them in buffers
    /// of its own, 4 words for each: the two halves of the address, the size, and nothing.
    pub fn regions(&self) -> Vec<(u32, u32)> {
        const MOST: usize = 16;
        if !self.global.is_used() {
            return Vec::new();
        }
        let is_place = |&&(buffer, word): &&(u32, u32)| {
            is_start((buffer, word)) && self.loaded.contains(&(buffer, word + 1))
        };
        self.loaded.iter().filter(is_place).take(MOST).copied().collect()
    }

    /// Whether it uses storage buffers, and whether it changes them.
    pub fn uses_storage(&self) -> (bool, bool) {
        (self.global.is_used(), self.global.writes())
    }
}

impl Translator<'_> {
    /// Instructions for memory, and those that only compute programs have.
    pub(super) fn memory_operation(&mut self, w: u64, top: u32) -> Option<()> {
        let (dst, a) = (bits(w, 0, 8), bits(w, 8, 8));
        let signed = |at: u32, count: u32| ((bits(w, at, count) << (32 - count)) as i32 >> (32 - count)) as u32;
        let global = format!("{}lobal", self.prefix('g'));
        match top {
            // Storage buffers.
            0xeed0..=0xeedf | 0x8000..=0xbfff => {
                let is_long = top < 0xc000;
                let is_store = if is_long { top >= 0xa000 } else { top & 8 != 0 };
                let (size, offset) =
                    if is_long { (bits(w, 53, 3), bits(w, 20, 32)) } else { (bits(w, 48, 3), signed(20, 24)) };
                self.access(&global, is_store, size, dst, a, offset)?;
            }
            // What a group shares.
            0xef48..=0xef4f | 0xef58..=0xef5f => {
                self.access("shared", top & 0x10 != 0, bits(w, 48, 3), dst, a, signed(20, 24))?;
            }
            0xed00..=0xedff => {
                let name = atomic(bits(w, 52, 4), bits(w, 49, 3))?;
                self.exchange(&global, name, dst, a, signed(28, 20), bits(w, 20, 8), None);
            }
            // Without a result.
            0xebf8..=0xebff => {
                let name = atomic(bits(w, 23, 3), bits(w, 20, 3))?;
                self.exchange(&global, name, ZERO as u32, a, signed(28, 20), dst, None);
            }
            0xeef0..=0xeeff if bits(w, 49, 1) == 0 => {
                let b = bits(w, 20, 8);
                self.exchange(&global, "compare", dst, a, signed(28, 20), b + 1, Some(b));
            }
            0xec00..=0xecff => {
                let kind = [0, 1, 7, 7][bits(w, 28, 2) as usize];
                let name = atomic(bits(w, 52, 4), kind)?;
                self.exchange("shared", name, dst, a, signed(30, 22) << 2, bits(w, 20, 8), None);
            }
            0xee00..=0xee3f if bits(w, 52, 2) == 0 => {
                let b = bits(w, 20, 8);
                self.exchange("shared", "compare", dst, a, signed(30, 22) << 2, b + 1, Some(b));
            }
            // Something that the hardware knows.
            0xf0c8..=0xf0cf => {
                let is_compute = self.stage == Stage::Compute;
                let value = match bits(w, 20, 8) {
                    // Which way is up.
                    0x12 => "0x3f800000u",
                    0x20 if is_compute => "(local_id.x | local_id.y << 16u | local_id.z << 26u)",
                    0x21 if is_compute => "local_id.x",
                    0x22 if is_compute => "local_id.y",
                    0x23 if is_compute => "local_id.z",
                    0x25 if is_compute => "group_id.x",
                    0x26 if is_compute => "group_id.y",
                    0x27 if is_compute => "group_id.z",
                    // The lanes that are equal to this one, below, up to it, above, and from it on. Each thread is alone.
                    0x38 | 0x3a => "1u",
                    0x39 => "0u",
                    0x3b => "0xfffffffeu",
                    0x3c => "0xffffffffu",
                    // The lane, whether a pixel only helps others, and clocks.
                    0 | 0x11 | 0x13 | 0x50..=0x5f => "0u",
                    _ => return None,
                };
                self.set(dst, value);
            }
            // Waiting for the rest of the group.
            0xf0a8..=0xf0af if self.stage == Stage::Compute => self.emit(format_args!("workgroupBarrier();")),
            0xf0a8..=0xf0af | 0xef98..=0xef9f => {}
            0xeb00..=0xeb7f | 0xea00..=0xeaff => self.image_operation(w, top)?,
            _ => return None,
        }
        Some(())
    }

    /// Remembers what is done with memory at the address in a register, and returns how the functions for that start.
    fn accesses(&mut self, name: &str, a: u32, add: impl Fn(&mut Accesses)) -> String {
        if name == "shared" {
            add(&mut self.out.shared);
            return name.into();
        }
        add(&mut self.out.global);
        let Some(start) = roots::root(&self.known, a).filter(|&start| is_start(start)) else { return name.into() };
        add(self.out.rooted.entry(start).or_default());
        rooted(name, start)
    }

    fn access(&mut self, name: &str, is_store: bool, size: u32, r: u32, a: u32, offset: u32) -> Option<()> {
        let name = self.accesses(name, a, |accesses| {
            accesses.loads |= !is_store;
            accesses.stores |= is_store;
        });
        let at = self.reg(a);
        self.emit(format_args!("{{ let at = {at} + {offset:#x}u;"));
        let small = match size {
            0 | 1 => 8,
            2 | 3 => 16,
            _ => 0,
        };
        if small != 0 {
            let part = format!("(at & 3u) * 8u, {small}u");
            if is_store {
                let value = self.reg(r);
                self.emit(format_args!("{name}_store(at, insertBits({name}_load(at), {value}, {part}));"));
            } else if size & 1 != 0 {
                self.set(r, &format!("u32(extractBits(bitcast<i32>({name}_load(at)), {part}))"));
            } else {
                self.set(r, &format!("extractBits({name}_load(at), {part})"));
            }
        } else {
            for i in 0..[1, 2, 4, 4][size as usize - 4] {
                let place = format!("at + {}u", i * 4);
                if is_store {
                    let value = if r as u8 == ZERO { "0u".into() } else { self.reg(r + i) };
                    self.emit(format_args!("{name}_store({place}, {value});"));
                } else if r as u8 != ZERO {
                    self.set(r + i, &format!("{name}_load({place})"));
                }
            }
        }
        self.emit(format_args!("}}"));
        Some(())
    }

    /// Changes a word in one step, and keeps what was there before.
    #[allow(clippy::too_many_arguments)]
    fn exchange(&mut self, name: &str, operation: &'static str, dst: u32, a: u32, offset: u32, v: u32, c: Option<u32>) {
        let name = self.accesses(name, a, |accesses| {
            accesses.atomics.insert(operation);
        });
        let (at, v) = (self.reg(a), self.reg(v));
        let c = c.map_or("0u".into(), |c| self.reg(c));
        self.emit(format_args!("{{ let old = {name}_{operation}({at} + {offset:#x}u, {v}, {c});"));
        self.set(dst, "old");
        self.emit(format_args!("}}"));
    }
}

/// The name of an atomic operation on numbers of some kind.
pub(super) fn atomic(operation: u32, kind: u32) -> Option<&'static str> {
    const SIGNED: u32 = 1;
    const FLOAT: u32 = 3;
    Some(match (operation, kind) {
        (0, 0 | SIGNED) => "add",
        (0, FLOAT) => "fadd",
        (1, 0) => "min",
        (1, SIGNED) => "smin",
        (2, 0) => "max",
        (2, SIGNED) => "smax",
        (3, 0) => "increment",
        (4, 0) => "decrement",
        (5, 0 | SIGNED) => "and",
        (6, 0 | SIGNED) => "or",
        (7, 0 | SIGNED) => "xor",
        (8, 0 | SIGNED | FLOAT) => "exchange",
        _ => return None,
    })
}
