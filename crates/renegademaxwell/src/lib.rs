// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/lib.rs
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

//! The Maxwell GPU as programs see it: command lists, engines and memory layouts. Nothing here draws or depends on a
//! host graphics interface. Method numbers follow NVIDIA's open documentation.

mod astc;
pub mod buffer;
mod copy;
mod counters;
mod fingerprint;
mod inline;
mod macros;
pub mod render;
pub mod shader;
mod three_d;
pub mod tiling;
mod two_d;

use std::collections::HashSet;

/// What the GPU needs from the rest of the system.
pub trait Host {
    /// Reads GPU virtual memory. `false` if any of it is not mapped.
    fn read(&self, at: u64, out: &mut [u8]) -> bool;
    fn write(&mut self, at: u64, data: &[u8]) -> bool;
    fn increment_syncpoint(&mut self, id: u32);
    /// The GPU's clock.
    fn time(&self) -> u64;
    /// The guest address behind a GPU address, which names surfaces.
    fn locate(&self, at: u64) -> Option<u64> {
        Some(at)
    }
    /// Starts to notice writes to a range, and gives the number of the watch. It stays the same until someone writes.
    /// `None` if that is not possible there.
    fn watch(&mut self, _at: u64, _size: usize) -> Option<u64> {
        None
    }
    /// Whether nothing wrote to the range since `watch` gave this number for it.
    fn unchanged(&self, _at: u64, _size: usize, _watch: Option<u64>) -> bool {
        false
    }
    /// What draws for the 3D engine, if anything does.
    fn renderer(&mut self) -> Option<&mut dyn render::Renderer> {
        None
    }
}

type Registers = [u32];

/// How the 3D engine treats the copies of its registers.
const SHADOW_MODE: usize = 0x49;
/// Methods have 13 bits.
const METHODS: usize = 0x2000;

/// A 40-bit address in two registers, the high one first.
fn address(r: &Registers, at: usize) -> u64 {
    ((r[at] as u64) << 32 | r[at + 1] as u64) & 0xff_ffff_ffff
}

/// Writes a semaphore, with the time if it is a long one.
fn release(host: &mut dyn Host, at: u64, payload: u64, short: bool) {
    let mut data = payload.to_le_bytes().to_vec();
    data.extend_from_slice(&host.time().to_le_bytes());
    let size = if short { 4 } else { 16 };
    if !host.write(at, &data[..size]) {
        renegadelog::warn!(Gpu, "The GPU released a semaphore at {at:#x}, which is not mapped");
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Class {
    None,
    TwoD,
    ThreeD,
    Compute,
    Inline,
    Copy,
}

impl Class {
    fn new(number: u32) -> Class {
        match number & 0xffff {
            0x902d => Class::TwoD,
            0xb197 => Class::ThreeD,
            0xb1c0 => Class::Compute,
            0xa140 => Class::Inline,
            0xb0b5 => Class::Copy,
            _ => Class::None,
        }
    }
}

struct Engine {
    class: Class,
    registers: Box<Registers>,
    upload: inline::Upload,
    macros: macros::Macros,
    /// Values of the 3D engine's registers that it can set again by itself.
    shadow: Box<Registers>,
    three_d: three_d::ThreeD,
}

/// Where the command reader is inside a command.
#[derive(Clone, Copy, Default)]
struct Pending {
    subchannel: usize,
    method: usize,
    left: u32,
    /// How often the method still moves on after a word.
    steps: u32,
}

/// A list of commands in GPU memory.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub at: u64,
    pub words: usize,
}

impl From<u64> for Entry {
    fn from(v: u64) -> Entry {
        Entry { at: v & 0xff_ffff_fffc, words: (v >> 42 & 0x1f_ffff) as usize }
    }
}

/// One stream of commands, with its own engine state.
pub struct Channel {
    host: [u32; 0x40],
    engines: Vec<Engine>,
    pending: Pending,
    /// The engine that may have a draw that waits for more instances.
    holder: Option<usize>,
    /// Things that were reported missing already.
    missing: HashSet<(Class, usize)>,
}

impl Default for Channel {
    fn default() -> Self {
        // The usual places, until a program binds its own.
        let classes = [Class::ThreeD, Class::Compute, Class::Inline, Class::TwoD, Class::Copy];
        let engines = (0..8)
            .map(|i| Engine {
                class: classes.get(i).copied().unwrap_or(Class::None),
                registers: vec![0; METHODS].into_boxed_slice(),
                upload: Default::default(),
                macros: Default::default(),
                shadow: vec![0; METHODS].into_boxed_slice(),
                three_d: Default::default(),
            })
            .collect();
        Channel { host: [0; 0x40], engines, pending: Pending::default(), holder: None, missing: HashSet::new() }
    }
}

/// Whether a method of the 3D engine is more than a register that others look at.
fn does_something(method: usize) -> bool {
    match method {
        0x45..=0x48 | 0x60..=0x6f | 0xb2 | 0xe0..=0xff | 0x35e | 0x586 | 0x5f8 | 0x674 | 0x6c3 | 0x8c4 | 0x8e4..=0x8f3 => true,
        0x904..=0x924 | counters::RESET => true,
        _ => false,
    }
}

impl Channel {
    /// Runs a list of commands to its end.
    pub fn run(&mut self, host: &mut dyn Host, entry: Entry) {
        let mut data = vec![0; entry.words * 4];
        if !host.read(entry.at, &mut data) {
            renegadelog::warn!(Gpu, "The GPU was given commands at {:#x}, which is not mapped", entry.at);
            return;
        }
        // The program may have changed textures since the last list.
        for engine in &mut self.engines {
            engine.three_d.epoch += 1;
            engine.three_d.deliver(host, false);
        }
        for word in data.chunks_exact(4) {
            self.word(host, u32::from_le_bytes(word.try_into().unwrap()));
        }
        (0..self.engines.len()).for_each(|i| self.finish_macro(host, i));
        self.engines.iter_mut().for_each(|e| e.three_d.release(host));
        self.holder = None;
        self.engines.iter_mut().for_each(|e| e.three_d.counters.correct(host));
    }

    /// Tells the program that the work is done, by incrementing a syncpoint once all results are in memory. That may be
    /// some time after this, see `complete`.
    pub fn end(&mut self, host: &mut dyn Host, syncpoint: u32) {
        self.signal(host, |host| host.increment_syncpoint(syncpoint));
    }

    /// Whether there is something that the program was not told yet.
    pub fn is_waiting(&self) -> bool {
        self.engines.iter().any(|e| e.three_d.is_waiting())
    }

    /// Waits for everything that is not finished.
    pub fn complete(&mut self, host: &mut dyn Host) {
        self.engines.iter_mut().for_each(|e| e.three_d.deliver(host, true));
    }

    /// Does something that says that everything before it is done.
    fn signal(&mut self, host: &mut dyn Host, tell: impl FnOnce(&mut dyn Host)) {
        self.engines.iter_mut().for_each(|e| e.three_d.settle_later(host));
        // Only one engine draws, so all of it can wait at the same place.
        match self.engines.iter_mut().rfind(|e| e.three_d.is_waiting()) {
            Some(engine) => tell(&mut engine.three_d.hold_signals(host)),
            None => tell(host),
        }
    }

    /// Puts all results in memory at once.
    pub fn finish(&mut self, host: &mut dyn Host) {
        self.settle(host);
    }

    fn word(&mut self, host: &mut dyn Host, word: u32) {
        if self.pending.left != 0 {
            let Pending { subchannel, method, .. } = self.pending;
            self.pending.left -= 1;
            if self.pending.steps != 0 {
                self.pending.steps -= 1;
                self.pending.method = (method + 1) % METHODS;
            }
            self.method(host, subchannel, method, word);
            return;
        }
        let (method, subchannel, count) = ((word & 0x1fff) as usize, (word >> 13 & 7) as usize, word >> 16 & 0x1fff);
        let steps = match word >> 29 {
            1 => count,
            3 => 0,
            5 => 1,
            4 => return self.method(host, subchannel, method, count),
            // Zero words are padding, and nothing else is used.
            _ => return,
        };
        self.pending = Pending { subchannel, method, left: count, steps };
    }

    /// Runs the macro that has all of its parameters now, if there is one.
    fn finish_macro(&mut self, host: &mut dyn Host, subchannel: usize) {
        let Some(call) = self.engines[subchannel].macros.take_call() else { return };
        // Out of the way, as the macro uses the rest of the engine.
        let macros = std::mem::take(&mut self.engines[subchannel].macros);
        let mut registers = std::mem::take(&mut self.engines[subchannel].registers);
        let index = call.0;
        let done = macros.run(call, &mut registers, |registers, method, value| {
            // Whoever reads registers has to see them in their place.
            std::mem::swap(&mut self.engines[subchannel].registers, registers);
            self.method(host, subchannel, method, value);
            std::mem::swap(&mut self.engines[subchannel].registers, registers);
        });
        self.engines[subchannel].registers = registers;
        self.engines[subchannel].macros = macros;
        if done.is_none() && self.missing.insert((Class::ThreeD, 0xe00 + index * 2)) {
            renegadelog::warn!(Gpu, "Macro {index} of the GPU's 3D engine is missing or bad");
        }
    }

    fn method(&mut self, host: &mut dyn Host, subchannel: usize, method: usize, value: u32) {
        // A draw waits for more instances of it, and nothing else may come before it.
        if let Some(i) = self.holder {
            let engine = &mut self.engines[i];
            // Macros only do something once they run.
            let is_macro = engine.class == Class::ThreeD && method >= 0xe00 && method < 0xf00;
            if i != subchannel || !is_macro && !three_d::repeat::repeats(&engine.registers, method, value) {
                engine.three_d.release(host);
                self.holder = None;
            }
        }
        if self.engines[subchannel].class == Class::ThreeD {
            if method >= 0xe00 && method < 0xf00 {
                if method % 2 == 0 {
                    self.finish_macro(host, subchannel);
                }
                return self.engines[subchannel].macros.parameter(method, value);
            }
            self.finish_macro(host, subchannel);
        }
        if let Some(register) = self.host.get_mut(method) {
            *register = value;
            return self.host_method(host, subchannel, method, value);
        }
        // Whatever may look at memory now has to see what shaders wrote.
        let registers = &self.engines[subchannel].registers;
        let looks = match self.engines[subchannel].class {
            // Draws look for themselves.
            Class::ThreeD => match method {
                // How much was recorded is known without looking at it, and programs ask after each draw.
                0x6c3 => !three_d::is_feedback_report(value) && counters::signal(registers, value).is_none(),
                _ => false,
            },
            Class::Compute | Class::Inline => method == 0x6c3 && counters::signal(registers, value).is_none(),
            Class::Copy => method == copy::LAUNCH,
            Class::TwoD => method == two_d::LAUNCH && two_d::places(&self.engines[subchannel].registers).is_none(),
            _ => false,
        };
        if looks {
            self.settle(host);
        }
        // These only look at some of it.
        let r = &self.engines[subchannel].registers;
        match (self.engines[subchannel].class, method) {
            (Class::ThreeD | Class::Compute | Class::Inline, inline::LAUNCH) => self.settle_for(host, [inline::target(r, value)]),
            (Class::TwoD, two_d::LAUNCH) => {
                if let Some(places) = two_d::places(r) {
                    self.settle_for(host, places);
                }
            }
            _ => {}
        }
        let engine = &mut self.engines[subchannel];
        let mut value = value;
        if engine.class == Class::ThreeD && method != SHADOW_MODE {
            const REPLAY: u32 = 3;
            match engine.registers[SHADOW_MODE] {
                // Both keep values, the second one only of some registers.
                0 | 1 => engine.shadow[method] = value,
                REPLAY => value = engine.shadow[method],
                _ => {}
            }
        }
        engine.registers[method] = value;
        if engine.class == Class::ThreeD && !does_something(method) {
            return;
        }
        let r = &engine.registers;
        let done = match (engine.class, method) {
            (Class::Copy, copy::LAUNCH) => copy::launch(r, host, value),
            (Class::ThreeD | Class::Compute | Class::Inline, inline::LAUNCH) => {
                engine.upload.start(r);
                Some(())
            }
            (Class::ThreeD | Class::Compute | Class::Inline, inline::DATA) => engine.upload.push(r, host, value),
            (Class::ThreeD, 0xb2) => {
                const INCREMENT: u32 = 1 << 20;
                if value & INCREMENT != 0 {
                    self.signal(host, |host| host.increment_syncpoint(value & 0xfff));
                }
                return;
            }
            (Class::ThreeD, 0x6c3) if three_d::is_feedback_report(value) => {
                engine.three_d.report_feedback(r, host, value);
                Some(())
            }
            (Class::ThreeD | Class::Compute, 0x6c3) if counters::signal(r, value).is_some() => {
                let (at, payload) = (address(r, 0x6c0), counters::signal(r, value).unwrap_or_default());
                self.signal(host, |host| release(host, at, payload, value >> 28 & 1 != 0));
                return;
            }
            (Class::ThreeD | Class::Compute, 0x6c3) => {
                engine.three_d.counters.report(r, host, value);
                Some(())
            }
            (Class::ThreeD, counters::RESET) => {
                engine.three_d.counters.reset(host, value);
                Some(())
            }
            (Class::ThreeD, 0x45..=0x48) => {
                engine.macros.upload(method, value);
                Some(())
            }
            // A call to the firmware, which says that it is done.
            (Class::ThreeD, 0x8c4) => {
                engine.registers[0xd00] = 1;
                Some(())
            }
            // Where points are recorded.
            (Class::ThreeD, 0xe0..=0xff) => {
                engine.three_d.restart_feedback(r, method);
                Some(())
            }
            // Data for the selected constant buffer.
            (Class::ThreeD, 0x8e4..=0x8f3) => {
                let at = address(r, 0x8e1) + r[0x8e3] as u64;
                engine.three_d.settle_for(host, [(at, 4)]);
                let done = host.write(at, &value.to_le_bytes());
                engine.registers[0x8e3] = r[0x8e3].wrapping_add(4);
                done.then_some(())
            }
            (Class::ThreeD, 0x904 | 0x90c | 0x914 | 0x91c | 0x924) => {
                engine.three_d.bind_constants(r, (method - 0x904) / 8, value);
                Some(())
            }
            (Class::ThreeD, 0x674) => {
                engine.three_d.clear(r, host, value);
                Some(())
            }
            // The start of a draw, which may be the next instance of the last one.
            (Class::ThreeD, 0x586) => {
                engine.three_d.begin(value);
                Some(())
            }
            // The number of vertices or indices comes last.
            (Class::ThreeD, 0x35e | 0x5f8) => {
                engine.three_d.draw(r, host, method == 0x5f8);
                self.holder = engine.three_d.is_holding().then_some(subchannel);
                Some(())
            }
            (Class::TwoD, two_d::LAUNCH) => two_d::launch(r, host),
            // Launching a job, which shares everything with draws.
            (Class::Compute, 0xaf) => {
                let r = std::mem::take(&mut engine.registers);
                if let Some(engine) = self.engines.iter_mut().find(|e| e.class == Class::ThreeD) {
                    engine.three_d.launch(&r, host);
                }
                self.engines[subchannel].registers = r;
                return;
            }
            _ => Some(()),
        };
        if done.is_none() {
            renegadelog::warn!(Gpu, "A transfer by the GPU's {:?} engine has a bad size or address", engine.class);
        }
    }

    fn settle_for<const N: usize>(&mut self, host: &mut dyn Host, places: [(u64, u64); N]) {
        self.engines.iter_mut().for_each(|e| e.three_d.settle_for(host, places));
    }

    fn settle(&mut self, host: &mut dyn Host) {
        self.engines.iter_mut().for_each(|e| e.three_d.settle(host));
    }

    /// Methods that the channel handles itself. Everything before them has finished, so nothing ever waits here.
    fn host_method(&mut self, host: &mut dyn Host, subchannel: usize, method: usize, value: u32) {
        match method {
            0 => self.engines[subchannel].class = Class::new(value),
            // The operation of a semaphore.
            7 if value & 0x1f == 2 => {
                let (at, payload) = (address(&self.host, 4), self.host[6] as u64);
                self.signal(host, |host| release(host, at, payload, value >> 24 & 1 != 0));
            }
            0x1d if value & 1 != 0 => self.signal(host, |host| host.increment_syncpoint(value >> 8 & 0xfff)),
            _ => {}
        }
    }
}
