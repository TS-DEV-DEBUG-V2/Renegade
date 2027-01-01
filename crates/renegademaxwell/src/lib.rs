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
mod etc2;
pub mod buffer;
mod copy;
mod counters;
mod fingerprint;
mod inline;
mod macros;
mod past;
mod reader;
pub mod render;
pub mod shader;
pub mod shown;
mod three_d;
pub mod tiling;
mod two_d;

use std::collections::HashSet;

use reader::Order;
pub use fingerprint::of as fingerprint;
pub use past::Past;
pub use reader::{Orders, Reader};

/// The guest address that was behind a range of GPU addresses, and the number of the watch there. Games put other memory
/// at the same GPU address, which may have been written long before.
pub type Watch = (u64, u64);

/// What the GPU needs from the rest of the system.
pub trait Host {
    /// Reads GPU virtual memory. `false` if any of it is not mapped.
    fn read(&self, at: u64, out: &mut [u8]) -> bool;
    fn write(&mut self, at: u64, data: &[u8]) -> bool;
    /// The same for a few constants, which programs often write again as they are. Then nothing else has to notice.
    fn write_constants(&mut self, at: u64, data: &[u8]) -> bool {
        self.write(at, data)
    }
    fn increment_syncpoint(&mut self, id: u32);

    /// Waits until a syncpoint has a value. Only those that others increment can be late.
    fn wait_for_syncpoint(&mut self, _id: u32, _value: u32) {}
    /// The GPU's clock.
    fn time(&self) -> u64;
    /// The guest address behind a GPU address, which names surfaces.
    fn locate(&self, at: u64) -> Option<u64> {
        Some(at)
    }
    /// Starts to notice writes to a range, and gives the number of the watch. It stays the same until someone writes.
    /// `None` if that is not possible there.
    fn watch(&mut self, _at: u64, _size: usize) -> Option<Watch> {
        None
    }
    /// Whether nothing wrote to the range since `watch` gave this for it, and the same memory is still there.
    fn unchanged(&self, _at: u64, _size: usize, _watch: Option<Watch>) -> bool {
        false
    }
    /// How many times the GPU itself wrote to memory.
    fn writes(&self) -> u64 {
        0
    }
    /// Whether the GPU certainly did not write to a range since there were that many writes.
    fn unwritten(&self, _at: u64, _size: usize, _since: u64) -> bool {
        false
    }
    /// Lets no program touch a range, by GPU address, until its contents were asked for. Then whoever answers calls `look`.
    /// If they are on their way already, it only has to wait for `is_back`. `false` if that is not possible there.
    fn sleep(&mut self, _at: u64, _size: usize, _is_coming: bool) -> bool {
        false
    }
    /// Notes whether the program touches such a range, also after its contents came.
    fn listen(&mut self, _at: u64, _size: usize) {}
    /// The places of those that it did touch since the last time.
    fn touched(&mut self) -> Vec<u64> {
        Vec::new()
    }
    /// Writes contents that such a range was waiting for. What the program wrote there in the meantime is newer.
    fn write_result(&mut self, at: u64, data: &[u8]) -> bool {
        self.write(at, data)
    }
    /// The contents of such a range are in memory again.
    fn is_back(&mut self, _at: u64, _size: usize) {}
    /// The number of the picture that the program makes now, and whether nobody will see it.
    fn picture(&self) -> (u64, bool) {
        (0, false)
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
    three_d: three_d::ThreeD,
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

/// What the subchannels usually are.
const CLASSES: [Class; 5] = [Class::ThreeD, Class::Compute, Class::Inline, Class::TwoD, Class::Copy];

/// One stream of commands, with its own engine state.
pub struct Channel {
    host: [u32; 0x40],
    engines: Vec<Engine>,
    /// The engine that may have a draw that waits for more instances.
    holder: Option<usize>,
    /// Where the number of instances of the next draw is, if that is not known.
    count: Option<u64>,
    /// Reads for `run`.
    reader: Reader,
}

impl Default for Channel {
    fn default() -> Self {
        let engines = (0..8)
            .map(|i| Engine {
                class: CLASSES.get(i).copied().unwrap_or(Class::None),
                registers: vec![0; METHODS].into_boxed_slice(),
                upload: Default::default(),
                three_d: Default::default(),
            })
            .collect();
        Channel { host: [0; 0x40], engines, holder: None, count: None, reader: Reader::default() }
    }
}

/// Whether a method of the 3D engine is more than a register that others look at.
const fn does_something(method: usize) -> bool {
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
        let mut orders = Orders::default();
        self.reader.read(entry.at, &data, &mut orders);
        self.follow(host, &orders);
    }

    /// Does what a `Reader` made of some lists. Use either this or `run`.
    pub fn follow(&mut self, host: &mut dyn Host, orders: &Orders) {
        self.look_again();
        self.start(host);
        for order in orders.iter() {
            match order {
                Order::Set(subchannel, method, value) => {
                    // A draw waits for more instances of it, and those would be different.
                    if self.holder.is_some() {
                        self.release(host);
                    }
                    self.engines[subchannel].registers[method] = value;
                }
                Order::Call(subchannel, method, value) => self.method(host, subchannel, method, value),
                Order::Again(again) => self.again(host, again),
                Order::Constants(subchannel, at, data) => {
                    if self.holder.is_some() {
                        self.release(host);
                    }
                    // SAFETY: words are bytes too.
                    let (_, data, _) = unsafe { data.align_to::<u8>() };
                    self.engines[subchannel].three_d.settle_for(host, [(at, data.len() as u64)]);
                    if !host.write_constants(at, data) {
                        renegadelog::warn!(Gpu, "Constants for {at:#x}, which is not mapped");
                    }
                }
                Order::Count(at) => self.count = Some(at),
                Order::End => {
                    self.release(host);
                    self.engines.iter_mut().for_each(|e| e.three_d.counters.correct(host));
                    self.start(host);
                }
            }
        }
    }

    /// Draws the next instances of the last draw.
    fn again(&mut self, host: &mut dyn Host, again: reader::again::Again) {
        let mut left = again.times;
        if self.holder == Some(again.subchannel) && self.count.is_none() {
            let engine = &mut self.engines[again.subchannel];
            left -= engine.three_d.repeat_many(&engine.registers, host, again.indexed, left);
        }
        for _ in 0..left {
            again.calls().into_iter().for_each(|(method, value)| self.method(host, again.subchannel, method, value));
        }
    }

    /// The program may have changed anything since the last list.
    fn look_again(&mut self) {
        self.engines.iter_mut().for_each(|e| e.three_d.next_list());
    }

    /// Hands over results that have arrived.
    fn start(&mut self, host: &mut dyn Host) {
        for engine in &mut self.engines {
            engine.three_d.deliver(host, false);
        }
    }

    /// Hands over the draw that waits, as nothing else may come before it.
    fn release(&mut self, host: &mut dyn Host) {
        if let Some(i) = self.holder.take() {
            self.engines[i].three_d.release(host);
        }
    }

    /// Tells the program that the work is done, by incrementing a syncpoint once all results are in memory. That may be
    /// some time after this, see `complete`.
    pub fn end(&mut self, host: &mut dyn Host, syncpoint: u32) {
        self.signal(host, |host| host.increment_syncpoint(syncpoint));
    }

    /// The program is about to touch part of guest memory, from start to end, and waits until this returns.
    pub fn look(&mut self, host: &mut dyn Host, from: u64, to: u64) {
        self.engines.iter_mut().for_each(|e| e.three_d.look(host, from, to));
    }

    /// Whether there is something that the program was not told yet.
    pub fn is_waiting(&self) -> bool {
        self.engines.iter().any(|e| e.three_d.is_waiting())
    }

    /// Waits for everything that is not finished.
    pub fn complete(&mut self, host: &mut dyn Host) {
        self.engines.iter_mut().for_each(|e| e.three_d.deliver(host, true));
    }

    /// The same, unless there is something else to do.
    pub fn complete_until(&mut self, host: &mut dyn Host, has_work: &dyn Fn() -> bool) {
        self.engines.iter_mut().for_each(|e| e.three_d.deliver_until(host, has_work));
    }

    /// Does something that says that everything before it is done.
    fn signal(&mut self, host: &mut dyn Host, tell: impl FnOnce(&mut dyn Host)) {
        self.engines.iter_mut().for_each(|e| e.three_d.settle_later(host));
        // Only one engine draws, so all of it can wait at the same place.
        match self.engines.iter_mut().rfind(|e| e.three_d.has_to_hold()) {
            Some(engine) => tell(&mut engine.three_d.hold_signals(host)),
            None => tell(host),
        }
    }

    /// Puts all results in memory at once.
    pub fn finish(&mut self, host: &mut dyn Host) {
        self.settle(host);
    }

    fn method(&mut self, host: &mut dyn Host, subchannel: usize, method: usize, value: u32) {
        if let Some(i) = self.holder {
            if i != subchannel || !three_d::repeat::repeats(&self.engines[i].registers, method, value) {
                self.release(host);
            }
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
                0x6c3 => !three_d::is_feedback_report(value) && counters::has_to_wait(registers, value),
                _ => false,
            },
            Class::Compute | Class::Inline => method == 0x6c3 && counters::has_to_wait(registers, value),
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
            // Where points are recorded.
            (Class::ThreeD, 0xe0..=0xff) => {
                engine.three_d.restart_feedback(r, method);
                Some(())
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
                match self.count.take() {
                    Some(at) => engine.three_d.draw_counted(r, host, method == 0x5f8, at),
                    None => engine.three_d.draw(r, host, method == 0x5f8),
                }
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

    #[track_caller]
    fn settle_for<const N: usize>(&mut self, host: &mut dyn Host, places: [(u64, u64); N]) {
        for engine in &mut self.engines {
            engine.three_d.settle_for(host, places);
        }
    }

    #[track_caller]
    fn settle(&mut self, host: &mut dyn Host) {
        for engine in &mut self.engines {
            engine.three_d.settle(host);
        }
    }

    /// Methods that the channel handles itself. Everything before them has finished, so nothing ever waits here.
    fn host_method(&mut self, host: &mut dyn Host, subchannel: usize, method: usize, value: u32) {
        // Whoever lets the GPU go on may have changed something before.
        if method == 7 && value & 0x1f != 2 || method == 0x1d && value & 1 == 0 {
            self.look_again();
        }
        match method {
            0 => self.engines[subchannel].class = Class::new(value),
            // The operation of a semaphore.
            7 if value & 0x1f == 2 => {
                let (at, payload) = (address(&self.host, 4), self.host[6] as u64);
                self.signal(host, |host| release(host, at, payload, value >> 24 & 1 != 0));
            }
            0x1d if value & 1 == 0 => host.wait_for_syncpoint(value >> 8 & 0xfff, self.host[0x1c]),
            0x1d if value & 1 != 0 => self.signal(host, |host| host.increment_syncpoint(value >> 8 & 0xfff)),
            _ => {}
        }
    }
}
