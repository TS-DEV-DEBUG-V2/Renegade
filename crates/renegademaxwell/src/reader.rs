// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/reader.rs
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

//! Reads lists of commands. This runs the macros and keeps the registers that decide what they do, and hands on only what
//! changes something. Nothing here looks at what the GPU did, so it can be far ahead of the rest, on another thread.

pub(super) mod again;

use super::macros::Macros;
use super::*;

/// What is left of some lists: what a `Channel` has to do, one after the other.
#[derive(Default)]
pub struct Orders {
    words: Vec<u32>,
    /// Where the last block of constants starts, and where its next word would go.
    constants: Option<(usize, u64)>,
    last: again::Last,
}

/// One of them.
#[derive(Debug, PartialEq)]
pub(super) enum Order<'a> {
    /// A register that only keeps its value, by subchannel.
    Set(usize, usize, u32),
    Call(usize, usize, u32),
    Again(again::Again),
    /// Constants for an address, for the 3D engine of a subchannel.
    Constants(usize, u64, &'a [u32]),
    /// Where the number of instances of the next draw is.
    Count(u64),
    /// The end of a list.
    End,
}

const SET: u32 = 0;
const CALL: u32 = 1;
const CONSTANTS: u32 = 2;
const END: u32 = 3;
/// In the rest of an end, for something else that only comes here because there is no other number left.
const COUNT: usize = 1;
const AGAIN: usize = 2;
const KIND: u32 = 30;
const SUBCHANNEL: u32 = 27;
const MOST_WORDS: usize = 1 << 20;

impl Orders {
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// In words.
    pub fn size(&self) -> usize {
        self.words.len()
    }

    fn head(kind: u32, subchannel: usize, rest: usize) -> u32 {
        kind << KIND | (subchannel as u32) << SUBCHANNEL | rest as u32
    }

    #[inline]
    fn set(&mut self, subchannel: usize, method: usize, value: u32) {
        self.constants = None;
        self.words.extend_from_slice(&[Orders::head(SET, subchannel, method), value]);
    }

    fn call(&mut self, subchannel: usize, method: usize, value: u32) {
        self.constants = None;
        self.words.extend_from_slice(&[Orders::head(CALL, subchannel, method), value]);
        self.fold(method);
    }

    fn end(&mut self) {
        self.constants = None;
        self.words.push(Orders::head(END, 0, 0));
    }

    /// The next draw has as many instances as a word at an address says.
    fn count(&mut self, at: u64) {
        self.constants = None;
        self.words.extend_from_slice(&[Orders::head(END, 0, COUNT), at as u32, (at >> 32) as u32]);
    }

    /// Goes on with the last block if it fits.
    fn constants(&mut self, subchannel: usize, at: u64, data: impl ExactSizeIterator<Item = u32>) {
        let count = data.len();
        let start = match self.constants.take() {
            Some((start, next)) if next == at && (self.words[start] & 0xff_ffff) as usize + count < MOST_WORDS => start,
            _ => {
                self.words.extend_from_slice(&[Orders::head(CONSTANTS, subchannel, 0), at as u32, (at >> 32) as u32]);
                self.words.len() - 3
            }
        };
        self.words[start] += count as u32;
        self.words.extend(data);
        self.constants = Some((start, at + count as u64 * 4));
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = Order<'_>> {
        let mut rest = &self.words[..];
        std::iter::from_fn(move || {
            let (&head, after) = rest.split_first()?;
            let subchannel = (head >> SUBCHANNEL & 7) as usize;
            let method = head as usize % METHODS;
            let (order, size) = match head >> KIND {
                SET => (Order::Set(subchannel, method, *after.first()?), 1),
                CALL => (Order::Call(subchannel, method, *after.first()?), 1),
                CONSTANTS => {
                    let count = (head & 0xff_ffff) as usize;
                    let at = *after.first()? as u64 | (*after.get(1)? as u64) << 32;
                    (Order::Constants(subchannel, at, after.get(2..2 + count)?), 2 + count)
                }
                _ if method == COUNT => (Order::Count(*after.first()? as u64 | (*after.get(1)? as u64) << 32), 2),
                _ if method == AGAIN => (Order::Again(again::Again::read(subchannel, after)?), again::Again::WORDS),
                _ => (Order::End, 0),
            };
            rest = &after[size..];
            Some(order)
        })
    }
}

/// Where the reader is inside a command.
#[derive(Clone, Copy, Default)]
struct Pending {
    subchannel: usize,
    method: usize,
    left: u32,
    /// How often the method still moves on after a word.
    steps: u32,
}

#[derive(Clone)]
struct Engine {
    class: Class,
    /// Those of the 3D engine as they will be.
    registers: Box<Registers>,
    /// Values of the registers that the engine can set again by itself.
    shadow: Box<Registers>,
    macros: Macros,
    /// Which constant buffer the other side thinks is selected.
    selected: [u32; 3],
}

/// The part of a `Channel` that reads. It has to get all lists in their order.
#[derive(Clone)]
pub struct Reader {
    engines: Vec<Engine>,
    pending: Pending,
    /// Where the parameters of a macro after the first one come from, if a list has them and nothing else. That is how
    /// programs draw what a shader decides.
    outside: Option<u64>,
    /// Where the number of instances is that the macro's draw gets.
    count: Option<u64>,
    /// Macros that were reported missing already.
    missing: HashSet<usize>,
}

impl Default for Reader {
    fn default() -> Reader {
        let engine = |i: usize| Engine {
            class: CLASSES.get(i).copied().unwrap_or(Class::None),
            registers: vec![0; METHODS].into_boxed_slice(),
            shadow: vec![0; METHODS].into_boxed_slice(),
            macros: Macros::default(),
            selected: [0; 3],
        };
        Reader { engines: (0..8).map(engine).collect(), pending: Pending::default(), outside: None, count: None, missing: HashSet::new() }
    }
}

/// The selected constant buffer, the place in it, and the methods that write there or make a program use it.
const SELECTED: usize = 0x8e0;
const PLACE: usize = 0x8e3;
const DATA: std::ops::RangeInclusive<usize> = 0x8e4..=0x8f3;
const USE: std::ops::RangeInclusive<usize> = 0x904..=0x924;
/// The 3D engine's copies are only used, and not written.
const REPLAY: u32 = 3;

/// What happens to a method of the 3D engine, for each.
const KINDS: [u8; METHODS] = {
    let mut all = [PLAIN; METHODS];
    let mut method = 0;
    while method < METHODS {
        let is_call = method < 0x40 || does_something(method) || method == inline::LAUNCH || method == inline::DATA;
        let is_special = method == SHADOW_MODE || method == 0x8c4 || method >= 0x45 && method <= 0x48;
        if method >= 0xe00 && method < 0xf00 {
            all[method] = MACRO;
        } else if is_special || method >= SELECTED && method <= 0x8f3 {
            all[method] = SPECIAL;
        } else if is_call {
            all[method] = CALLED;
        }
        method += 1;
    }
    all
};
const PLAIN: u8 = 0;
const CALLED: u8 = 1;
const MACRO: u8 = 2;
const SPECIAL: u8 = 3;

impl Reader {
    /// Reads a list from its start to its end, which is at an address. The end may be in the middle of a command.
    pub fn read(&mut self, at: u64, list: &[u8], out: &mut Orders) {
        let mut data = list;
        self.outside = self.is_only_draw(list.len() / 4).then_some(at);
        while let Some((word, rest)) = data.split_first_chunk() {
            data = rest;
            self.word(out, u32::from_le_bytes(*word));
            if self.pending.left > 1 {
                let done = self.take_constants(out, data);
                data = &data[done..];
            }
        }
        for i in 0..self.engines.len() {
            // The rest of the parameters may be in the next list.
            if self.pending.left == 0 || self.pending.subchannel != i {
                self.finish_macro(out, i);
            }
        }
        self.outside = None;
        out.end();
    }

    /// Whether a list of some words is exactly what a macro that draws still needs: how many vertices or indices, how many
    /// instances, and where they start.
    fn is_only_draw(&self, words: usize) -> bool {
        let Pending { subchannel, method, left, .. } = self.pending;
        let engine = &self.engines[subchannel];
        (words == 4 || words == 5) && left as usize == words && engine.class == Class::ThreeD && KINDS[method] == MACRO && engine.macros.parameters() == 1
    }

    #[inline]
    fn word(&mut self, out: &mut Orders, word: u32) {
        if self.pending.left != 0 {
            let Pending { subchannel, method, .. } = self.pending;
            self.pending.left -= 1;
            if self.pending.steps != 0 {
                self.pending.steps -= 1;
                self.pending.method = (method + 1) % METHODS;
            }
            self.method(out, subchannel, method, word);
            return;
        }
        let (method, subchannel, count) = ((word & 0x1fff) as usize, (word >> 13 & 7) as usize, word >> 16 & 0x1fff);
        let steps = match word >> 29 {
            1 => count,
            3 => 0,
            5 => 1,
            4 => return self.method(out, subchannel, method, count),
            // Zero words are padding, and nothing else is used.
            _ => return,
        };
        self.pending = Pending { subchannel, method, left: count, steps };
    }

    /// Takes the constants that a list goes on with at once, and returns the size of what is done.
    fn take_constants(&mut self, out: &mut Orders, data: &[u8]) -> usize {
        let Pending { subchannel, method, left, steps } = self.pending;
        let last = method + left.saturating_sub(1).min(steps) as usize;
        let count = (left as usize).min(data.len() / 4);
        if count < 2 || !DATA.contains(&method) || !DATA.contains(&last) || self.engines[subchannel].class != Class::ThreeD {
            return 0;
        }
        self.finish_macro(out, subchannel);
        let engine = &mut self.engines[subchannel];
        if engine.registers[SHADOW_MODE] == REPLAY {
            return 0;
        }
        let words = data[..count * 4].chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap()));
        let at = address(&engine.registers, SELECTED + 1) + engine.registers[PLACE] as u64;
        out.constants(subchannel, at, words.clone());
        engine.registers[PLACE] = engine.registers[PLACE].wrapping_add(count as u32 * 4);
        for (i, word) in words.enumerate().take(DATA.count()) {
            let method = method + i.min(steps as usize);
            (engine.registers[method], engine.shadow[method]) = (word, word);
        }
        self.pending.left -= count as u32;
        let steps = steps.min(count as u32);
        self.pending.steps -= steps;
        self.pending.method += steps as usize;
        count * 4
    }

    /// Runs the macro that has all of its parameters now, if there is one.
    fn finish_macro(&mut self, out: &mut Orders, subchannel: usize) {
        let Some((index, mut parameters)) = self.engines[subchannel].macros.take_call() else { return };
        // Shaders may not have written the number of instances yet, so it is one here, and the draw looks for the real one.
        if let (Some(at), Some(instances)) = (self.outside.take(), parameters.get_mut(2)) {
            *instances = 1;
            self.count = Some(at + 4);
        }
        // Out of the way, as the macro uses the rest of the engine.
        let macros = std::mem::take(&mut self.engines[subchannel].macros);
        let mut registers = std::mem::take(&mut self.engines[subchannel].registers);
        let done = macros.run((index, &parameters), &mut registers, |registers, method, value| {
            // Whoever reads registers has to see them in their place.
            std::mem::swap(&mut self.engines[subchannel].registers, registers);
            self.method(out, subchannel, method, value);
            std::mem::swap(&mut self.engines[subchannel].registers, registers);
        });
        self.engines[subchannel].registers = registers;
        self.engines[subchannel].macros = macros;
        self.engines[subchannel].macros.done(parameters);
        self.count = None;
        if done.is_none() && self.missing.insert(index) {
            renegadelog::warn!(Gpu, "Macro {index} of the GPU's 3D engine is missing or bad");
        }
    }

    fn method(&mut self, out: &mut Orders, subchannel: usize, method: usize, value: u32) {
        if self.engines[subchannel].class != Class::ThreeD {
            if method == 0 {
                self.engines[subchannel].class = Class::new(value);
            }
            return out.call(subchannel, method, value);
        }
        let kind = KINDS[method % METHODS];
        if kind == MACRO {
            if method % 2 == 0 {
                self.finish_macro(out, subchannel);
            }
            return self.engines[subchannel].macros.parameter(method, value);
        }
        if self.engines[subchannel].macros.is_calling() {
            self.finish_macro(out, subchannel);
        }
        if method < 0x40 {
            if method == 0 {
                self.engines[subchannel].class = Class::new(value);
            }
            return out.call(subchannel, method, value);
        }
        let engine = &mut self.engines[subchannel];
        let mut value = value;
        match engine.registers[SHADOW_MODE] {
            _ if method == SHADOW_MODE => {}
            // Both keep values, the second one only of some registers.
            0 | 1 => engine.shadow[method] = value,
            REPLAY => value = engine.shadow[method],
            _ => {}
        }
        let before = std::mem::replace(&mut engine.registers[method], value);
        match kind {
            // Programs set most registers to what they are already.
            PLAIN if before == value => {}
            PLAIN => out.set(subchannel, method, value),
            CALLED => {
                if USE.contains(&method) {
                    for (i, known) in engine.selected.iter_mut().enumerate() {
                        let new = engine.registers[SELECTED + i];
                        if std::mem::replace(known, new) != new {
                            out.set(subchannel, SELECTED + i, new);
                        }
                    }
                }
                if method == 0x35e || method == 0x5f8 {
                    self.count.take().into_iter().for_each(|at| out.count(at));
                }
                out.call(subchannel, method, value);
            }
            _ => match method {
                0x45..=0x48 => engine.macros.upload(method, value),
                // A call to the firmware, which says that it is done.
                0x8c4 => engine.registers[0xd00] = 1,
                method if DATA.contains(&method) => {
                    let at = address(&engine.registers, SELECTED + 1) + engine.registers[PLACE] as u64;
                    out.constants(subchannel, at, std::iter::once(value));
                    engine.registers[PLACE] = engine.registers[PLACE].wrapping_add(4);
                }
                _ => {}
            },
        }
    }
}

#[test]
fn only_what_changes_is_handed_on() {
    let mut reader = Reader::default();
    let mut out = Orders::default();
    let list = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let one = |method: u32, value: u32| [4 << 29 | value << 16 | method, 0];
    let all = [
        one(0x458, 5), one(0x458, 5), one(0x458, 6), one(0x8e2, 0x100), one(0x8e3, 8), one(0x8e4, 1), one(0x8e4, 2), one(0x8e3, 16),
        one(0x8e4, 3), one(0x8e3, 0), one(0x8e4, 4), one(0x904, 1), one(0x904, 1),
    ];
    reader.read(0, &list(all.as_flattened()), &mut out);
    let orders: Vec<_> = out.iter().collect();
    let right = [
        Order::Set(0, 0x458, 5), Order::Set(0, 0x458, 6), Order::Constants(0, 0x108, &[1, 2, 3]), Order::Constants(0, 0x100, &[4]),
        Order::Set(0, 0x8e2, 0x100), Order::Call(0, 0x904, 1), Order::Call(0, 0x904, 1), Order::End,
    ];
    assert_eq!(orders, right);
}

#[test]
fn a_macro_gets_its_parameters_from_another_list() {
    let mut reader = Reader::default();
    let mut out = Orders::default();
    let list = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let one = |method: u32, value: u32| 4 << 29 | value << 16 | method;
    // The method, then as many indices as the second parameter says, for each instance that the third one counts.
    let code = [
        1 | 1 << 8 | 2 << 4 | 0x5f8 << 14,
        2 << 8,
        3 << 8,
        // Skips the draw if there is no instance.
        7 | 1 << 5 | 3 << 11 | 2 << 14,
        1 | 4 << 4 | 2 << 11 | 1 << 7,
        1 | 1 << 4 | 1 << 7,
        1 | 1 << 4,
    ];
    let mut start = vec![one(0x45, 0)];
    code.iter().for_each(|&c| start.extend([1 << 29 | 1 << 16 | 0x46, c]));
    start.extend([one(0x47, 0), one(0x48, 0), 5 << 29 | 6 << 16 | 0xe00, 4]);
    reader.read(0x1000, &list(&start), &mut out);
    reader.read(0x2000, &list(&[36, 0, 0, 0, 0]), &mut out);
    reader.read(0x3000, &list(&[one(0x5f8, 3)]), &mut out);
    let orders: Vec<_> = out.iter().collect();
    let right = [Order::End, Order::Count(0x2004), Order::Call(0, 0x5f8, 36), Order::End, Order::Call(0, 0x5f8, 3), Order::End];
    assert_eq!(orders, right);
}
