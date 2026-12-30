// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/copy.rs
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

//! The copy engine, `MAXWELL_DMA_COPY_A`.

use crate::buffer::Buffer;
use crate::tiling::Layout;
use crate::{address, Host, Registers};

const SEMAPHORE: usize = 0x240 / 4;
pub const LAUNCH: usize = 0x300 / 4;
const OFFSET_IN: usize = 0x400 / 4;
const OFFSET_OUT: usize = 0x408 / 4;
const PITCH_IN: usize = 0x410 / 4;
const PITCH_OUT: usize = 0x414 / 4;
const LINE_LENGTH: usize = 0x418 / 4;
const LINE_COUNT: usize = 0x41c / 4;
const REMAP_CONSTANTS: usize = 0x700 / 4;
const REMAP: usize = 0x708 / 4;
/// Block size, width, height, depth, layer and origin.
const TILED_OUT: usize = 0x70c / 4;
const TILED_IN: usize = 0x728 / 4;

/// More than the console has room for.
const MAX_COPY: usize = 1 << 29;

/// One side of a copy.
enum Side {
    Pitch { at: u64, pitch: usize },
    Tiled { at: u64, layout: Layout, x: usize, y: usize, z: usize },
}

impl Side {
    fn new(r: &Registers, offset: usize, pitch: usize, tiled: Option<usize>, unit: usize) -> Option<Side> {
        let at = address(r, offset);
        let Some(t) = tiled else { return Some(Side::Pitch { at, pitch: r[pitch] as usize }) };
        let (block, origin) = (r[t], r[t + 5]);
        let layout = Layout::new(
            (r[t + 1] as usize).checked_mul(unit)?,
            r[t + 2] as usize,
            r[t + 3].max(1) as usize,
            block >> 4 & 15,
            block >> 8 & 15,
        )?;
        let (x, y) = ((origin & 0xffff) as usize * unit, (origin >> 16) as usize);
        Some(Side::Tiled { at, layout, x, y, z: r[t + 4] as usize })
    }

    fn read(&self, host: &mut dyn Host, line: usize, count: usize) -> Option<Buffer> {
        let mut out = Buffer::new(line * count);
        if self.read_drawn(host, line, &mut out).is_some() {
            return Some(out);
        }
        // The surface may be narrower than its lines.
        if matches!(self, Side::Tiled { .. }) {
            out.fill(0);
        }
        match *self {
            Side::Pitch { at, pitch } if pitch == line || count == 1 => host.read(at, &mut out).then_some(())?,
            Side::Pitch { at, pitch } => {
                for (i, part) in out.chunks_exact_mut(line).enumerate() {
                    host.read(at + (i * pitch) as u64, part).then_some(())?;
                }
            }
            Side::Tiled { at, layout, x, y, z } => {
                let range = layout.lines(y..y + count, z).filter(|r| r.len() <= MAX_COPY)?;
                let mut tiled = Buffer::new(range.len());
                host.read(at + range.start as u64, &mut tiled).then_some(())?;
                for (i, part) in out.chunks_exact_mut(line).enumerate() {
                    layout.read_line(&tiled, range.start, x, y + i, z, part);
                }
            }
        }
        Some(out)
    }

    /// The same if it was drawn, as memory does not have it then. Copies know nothing about pixels but their size.
    fn read_drawn(&self, host: &mut dyn Host, line: usize, out: &mut [u8]) -> Option<()> {
        let Side::Tiled { at, x, y, z: 0, .. } = *self else { return None };
        let drawn = crate::two_d::contents(host, at)?;
        for (i, part) in out.chunks_exact_mut(line).enumerate() {
            part.copy_from_slice(drawn.line(y + i).get(x..x + line)?);
        }
        Some(())
    }

    fn write(&self, host: &mut dyn Host, line: usize, data: &[u8]) -> Option<()> {
        let count = data.len() / line;
        match *self {
            Side::Pitch { at, pitch } if pitch == line || count == 1 => host.write(at, data).then_some(()),
            Side::Pitch { at, pitch } => data
                .chunks_exact(line)
                .enumerate()
                .try_for_each(|(i, part)| host.write(at + (i * pitch) as u64, part).then_some(())),
            Side::Tiled { at, layout, x, y, z } => {
                let range = layout.lines(y..y + count, z).filter(|r| r.len() <= MAX_COPY)?;
                let start = at + range.start as u64;
                let mut tiled = Buffer::new(range.len());
                host.read(start, &mut tiled).then_some(())?;
                for (i, part) in data.chunks_exact(line).enumerate() {
                    layout.write_line(&mut tiled, range.start, x, y + i, z, part);
                }
                host.write(start, &tiled).then_some(())
            }
        }
    }
}

/// Rearranges the components of each pixel, and fills in constants.
struct Remap {
    size: usize,
    from: usize,
    to: usize,
    components: [u32; 4],
    constants: [[u8; 4]; 2],
}

impl Remap {
    const KEEP: u32 = 6;

    fn new(r: &Registers) -> Remap {
        let v = r[REMAP];
        let field = |at: u32| (v >> at & 3) as usize + 1;
        Remap {
            size: field(16),
            from: field(20),
            to: field(24),
            components: [v & 7, v >> 4 & 7, v >> 8 & 7, v >> 12 & 7],
            constants: [r[REMAP_CONSTANTS].to_le_bytes(), r[REMAP_CONSTANTS + 1].to_le_bytes()],
        }
    }

    fn apply(&self, source: &[u8], target: &mut [u8]) {
        let size = self.size;
        for (from, to) in source.chunks_exact(size * self.from).zip(target.chunks_exact_mut(size * self.to)) {
            for (component, to) in self.components.iter().zip(to.chunks_exact_mut(size)) {
                match *component {
                    c @ 0..=3 => match from.get(c as usize * size..(c as usize + 1) * size) {
                        Some(from) => to.copy_from_slice(from),
                        None => to.fill(0),
                    },
                    c @ 4..=5 => to.copy_from_slice(&self.constants[c as usize - 4][..size]),
                    _ => {}
                }
            }
        }
    }
}

/// Runs the copy that `flags` starts. `None` if it touches memory that is not there or makes no sense.
pub fn launch(r: &Registers, host: &mut dyn Host, flags: u32) -> Option<()> {
    let has = |bit: u32| flags >> bit & 1 != 0;
    let copied = if flags & 3 != 0 { copy(r, host, has(7), has(8), has(9), has(10)) } else { Some(()) };
    let release = flags >> 3 & 3;
    if release != 0 {
        crate::release(host, address(r, SEMAPHORE), r[SEMAPHORE + 2] as u64, release == 1);
    }
    copied
}

fn copy(r: &Registers, host: &mut dyn Host, pitch_in: bool, pitch_out: bool, many: bool, remapped: bool) -> Option<()> {
    let remap = remapped.then(|| Remap::new(r));
    let (unit_in, unit_out) = remap.as_ref().map_or((1, 1), |m| (m.size * m.from, m.size * m.to));
    let length = r[LINE_LENGTH] as usize;
    let count = if many { r[LINE_COUNT] as usize } else { 1 };
    if length == 0 || count == 0 {
        return Some(());
    }
    let (line_in, line_out) = (length * unit_in, length * unit_out);
    if line_in.max(line_out).checked_mul(count)? > MAX_COPY {
        return None;
    }
    let from = Side::new(r, OFFSET_IN, PITCH_IN, (!pitch_in).then_some(TILED_IN), unit_in)?;
    let to = Side::new(r, OFFSET_OUT, PITCH_OUT, (!pitch_out).then_some(TILED_OUT), unit_out)?;
    let Some(remap) = remap else {
        let data = from.read(host, line_in, count)?;
        return to.write(host, line_out, &data);
    };
    let source = if remap.components.iter().take(remap.to).any(|&c| c < 4) {
        from.read(host, line_in, count)?
    } else {
        // A fill, whose source need not exist.
        let mut zeros = Buffer::new(line_in * count);
        zeros.fill(0);
        zeros
    };
    let mut target = if remap.components.iter().take(remap.to).any(|&c| c >= Remap::KEEP) {
        to.read(host, line_out, count)?
    } else {
        // Every component is written.
        Buffer::new(line_out * count)
    };
    remap.apply(&source, &mut target);
    to.write(host, line_out, &target)
}
