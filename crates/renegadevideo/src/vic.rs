// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/vic.rs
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

//! The part that converts and puts together pictures, which films use to get colors that the GPU can show. A structure
//! says what comes from where.

mod colors;
mod formats;

use std::sync::atomic::{AtomicBool, Ordering};

use crate::commands::Commands;
use crate::fields::Fields;
use crate::registers::Registers;
use crate::surface::{Kind, Surface};
use crate::{load, Memory};
use colors::{Change, Matrix, Row};
use formats::{Format, Lines, Source};

#[derive(Default)]
pub struct Vic {
    commands: Commands,
    registers: Registers,
}

const CONFIG: u32 = 0x708;
const CONFIG_SIZE: usize = 0x610;
const OUTPUT: u32 = 0x720;
const INPUT: u32 = 0x400;
/// Between two inputs that are put on top of each other.
const INPUT_STEP: u32 = 0x60;
const SLOTS: usize = 8;
const SLOT: usize = 0x90;
const SLOT_SIZE: usize = 0xb0;

/// A rectangle, whose last column and line are inside.
#[derive(Clone, Copy, Debug)]
struct Area {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
}

impl Area {
    fn read(fields: &Fields, at: usize) -> Area {
        let side = |i: usize| (fields.u16(at + i * 2) & 0x3fff) as usize;
        Area { left: side(0), right: side(1), top: side(2), bottom: side(3) }
    }

    fn width(&self) -> usize {
        (self.right + 1).saturating_sub(self.left)
    }

    fn height(&self) -> usize {
        (self.bottom + 1).saturating_sub(self.top)
    }
}

/// Where a surface is said to be, and in which form.
struct Described {
    format: u32,
    kind: Kind,
    /// Samples in a line and lines, for brightness and for colors.
    sizes: [(usize, usize); 2],
}

impl Described {
    fn read(fields: &Fields, at: usize) -> Described {
        let mut parts = fields.parts(at);
        let format = parts.next(7);
        parts.next(4);
        let (kind, block) = (parts.next(4), parts.next(4));
        let size = |i: usize| {
            let mut parts = fields.parts(at + 8 + i * 4);
            (parts.next(14) as usize + 1, parts.next(14) as usize + 1)
        };
        Described { format, kind: if kind == 0 { Kind::Lines } else { Kind::Blocks(block) }, sizes: [size(0), size(1)] }
    }

    fn surface(&self, format: &Format, plane: usize, at: u64) -> Surface {
        let (width, height) = self.sizes[(plane != 0) as usize];
        // Lines start at multiples of this in every surface.
        const ALIGNMENT: usize = 64;
        let pitch = (width * format.plane_bytes(plane)).next_multiple_of(ALIGNMENT);
        Surface { at, pitch, height, kind: self.kind }
    }
}

/// One of the pictures that are put together.
struct Slot {
    source: Source,
    /// In parts of 65536 of a sample.
    from: [u32; 4],
    to: Area,
    matrix: Matrix,
}

impl Slot {
    fn read(fields: &Fields, i: usize, registers: &Registers, memory: &dyn Memory, output: &Format) -> Result<Slot, String> {
        let at = SLOT + i * SLOT_SIZE;
        let described = Described::read(fields, at + 0x40);
        let format = Format::of(described.format).ok_or_else(|| format!("Pictures of format {}", described.format))?;
        let plane = |plane: usize| {
            let address = registers.address(INPUT + i as u32 * INPUT_STEP + plane as u32 * 4);
            described.surface(&format, plane, address).load(memory)
        };
        let planes = (0..format.planes()).map(plane).collect::<Option<Vec<_>>>().ok_or("A picture is not there")?;
        let matrix = Matrix::read(fields, at + 0x60).unwrap_or_else(|| Matrix::between(format.is_yuv(), output.is_yuv()));
        Ok(Slot {
            source: Source { format, planes },
            from: std::array::from_fn(|side| fields.u32(at + 0x20 + side * 4) & 0x3fff_ffff),
            to: Area::read(fields, at + 0x30),
            matrix,
        })
    }

    /// Paints its part of a line.
    #[inline(always)]
    fn paint(&self, y: usize, line: &mut Row, room: &mut Row, lines: &mut Lines) {
        let (width, height) = (self.to.width(), self.to.height());
        if y < self.to.top || y > self.to.bottom || self.to.left >= line.width() || width == 0 {
            return;
        }
        let [left, right, top, bottom] = self.from.map(|v| v as usize);
        // Both ends are inside, so a picture of the same size moves on by exactly one.
        let step = |from: usize, to: usize, count: usize| if count > 1 { to.saturating_sub(from) / (count - 1) } else { 0 };
        let line_at = (top + (y - self.to.top) * step(top, bottom, height) + 0x8000) >> 16;
        let count = width.min(line.width() - self.to.left);
        room.resize(count);
        self.source.line(line_at, left, step(left, right, width), room, lines);
        self.matrix.apply(room);
        line.put(self.to.left, room);
    }
}

impl Vic {
    /// Runs a list of commands. An error says what could not be converted.
    pub fn run(&mut self, words: &[u32], memory: &dyn Memory) -> Result<(), String> {
        let Vic { commands, registers } = self;
        let mut result = Ok(());
        commands.run(words, |method, value| {
            if registers.write(method, value) {
                let done = convert(registers, memory);
                result = std::mem::replace(&mut result, Ok(())).and(done);
            }
        });
        result
    }
}

fn convert(registers: &Registers, memory: &dyn Memory) -> Result<(), String> {
    let config = load(memory, registers.address(CONFIG), CONFIG_SIZE).ok_or("The description of the work is not there")?;
    let fields = Fields(&config);
    let described = Described::read(&fields, 0x20);
    let format = Format::of(described.format).ok_or_else(|| format!("Pictures of format {}", described.format))?;
    let mut background = fields.long_parts(0x10);
    background.next(6);
    let background: [i32; 4] = std::array::from_fn(|_| background.next(10) as i32);
    let whole = Area::read(&fields, 0x18);
    let mut size = fields.parts(0x24);
    let (width, height) = (size.next(14) as usize + 1, size.next(14) as usize + 1);

    let is_on = |i: usize| fields.u32(SLOT + i * SLOT_SIZE) & 1 != 0;
    let slots = (0..SLOTS).filter(|&i| is_on(i)).map(|i| Slot::read(&fields, i, registers, memory, &format));
    let slots = slots.collect::<Result<Vec<_>, _>>()?;
    let last = Matrix::read(&fields, 0x30);

    let sizes: Vec<usize> = (0..format.planes()).map(|p| width.div_ceil(format.shrinks(p).0) * format.plane_bytes(p)).collect();
    let surfaces: Vec<Surface> = (0..format.planes())
        .map(|p| {
            let mut surface = described.surface(&format, p, registers.address(OUTPUT + p as u32 * 4));
            surface.height = height.div_ceil(format.shrinks(p).1);
            surface.pitch = surface.pitch.max(sizes[p]);
            surface
        })
        .collect();
    let work = Work { slots, whole, background, last, format, width, sizes, surfaces };
    // Every thread makes some rows of blocks, which are next to each other in memory.
    const THREADS: usize = 4;
    let shrink = work.format.shrinks(1).1;
    let share = height.div_ceil(THREADS).next_multiple_of(described.kind.lines() * shrink);
    let is_done = AtomicBool::new(true);
    std::thread::scope(|scope| {
        for start in (0..height).step_by(share) {
            let end = (start + share).min(height);
            let (work, is_done) = (&work, &is_done);
            let band = move || {
                if work.band(start, end, memory).is_none() {
                    is_done.store(false, Ordering::Relaxed);
                }
            };
            if end == height { band() } else { drop(scope.spawn(band)) }
        }
    });
    is_done.into_inner().then_some(()).ok_or_else(|| "There is no place for the picture".into())
}

/// Everything that is known before the first line.
struct Work {
    slots: Vec<Slot>,
    whole: Area,
    background: [i32; 4],
    last: Change,
    format: Format,
    width: usize,
    /// Bytes in a line of each plane.
    sizes: Vec<usize>,
    surfaces: Vec<Surface>,
}

impl Work {
    /// Makes some of the lines, with the widest instructions that this computer has.
    fn band(&self, start: usize, end: usize, memory: &dyn Memory) -> Option<()> {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            #[target_feature(enable = "avx2")]
            fn wide(work: &Work, start: usize, end: usize, memory: &dyn Memory) -> Option<()> {
                work.lines(start, end, memory)
            }
            // SAFETY: the computer has these instructions.
            return unsafe { wide(self, start, end, memory) };
        }
        self.lines(start, end, memory)
    }

    #[inline(always)]
    fn lines(&self, start: usize, end: usize, memory: &dyn Memory) -> Option<()> {
        let sizes = &self.sizes;
        let mut parts: Vec<_> = self.surfaces.iter().enumerate().map(|(p, surface)| {
            let shrink = self.format.shrinks(p).1;
            surface.part(start / shrink, end.div_ceil(shrink), sizes[p], memory)
        }).collect::<Option<_>>()?;
        let (mut line, mut room, mut packed) = (Row::default(), Row::default(), vec![0; sizes[0].max(self.width * 4)]);
        let mut lines: Vec<Lines> = self.slots.iter().map(|_| Lines::default()).collect();
        for y in start..end {
            line.resize(self.width);
            line.fill(self.background);
            if (self.whole.top..=self.whole.bottom).contains(&y) {
                self.slots.iter().zip(&mut lines).for_each(|(s, lines)| s.paint(y, &mut line, &mut room, lines));
            }
            if let Some(last) = &self.last {
                last.apply(&mut line);
            }
            for (p, part) in parts.iter_mut().enumerate() {
                let shrink = self.format.shrinks(p).1;
                if y % shrink == 0 {
                    self.format.pack(p, &line, &mut packed[..sizes[p]]);
                    part.put((y - start) / shrink, &packed[..sizes[p]]);
                }
            }
        }
        parts.into_iter().try_for_each(|p| p.finish(memory))
    }
}
