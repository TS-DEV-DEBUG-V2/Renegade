// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/two_d.rs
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

//! The 2D engine, `FERMI_TWOD_A`, which copies between surfaces and may stretch them.

mod drawn;
pub(crate) use drawn::contents;

use crate::buffer::Buffer;
use crate::tiling::Layout;
use crate::{address, Host, Registers};

/// The last register of a blit, which starts it.
pub const LAUNCH: usize = 0x8dc / 4;
const TARGET: usize = 0x200 / 4;
const SOURCE: usize = 0x230 / 4;
const FILTER: usize = 0x88c / 4;
/// The place and size in the target.
const PLACE: usize = 0x8b0 / 4;
/// How far to move in the source for each pixel, and where to start. All of them are a fraction and a whole part.
const STEP: usize = 0x8c0 / 4;
const START: usize = 0x8d0 / 4;

/// More than the console has room for.
const MAX_SIZE: usize = 1 << 29;

struct Surface {
    at: u64,
    width: usize,
    height: usize,
    /// Bytes in a pixel.
    unit: usize,
    /// How it is laid out, or how far apart its lines are.
    layout: Result<Layout, usize>,
}

impl Surface {
    fn new(r: &Registers, first: usize) -> Option<Surface> {
        let unit = match r[first] {
            // Four floats, and two or four halves of them.
            0xc0..=0xc2 => 16,
            0xc6..=0xce => 8,
            0xf3..=0xf7 => 1,
            0xe8..=0xf2 => 2,
            0xcf..=0xe7 | 0xf8..=0xff => 4,
            _ => return None,
        };
        let (width, height) = (r[first + 6] as usize, r[first + 7] as usize);
        let layout = if r[first + 1] != 0 {
            Err(r[first + 5] as usize)
        } else {
            let block = r[first + 2];
            let line = width.checked_mul(unit)?;
            Ok(Layout::new(line, height, r[first + 3].max(1) as usize, block >> 4 & 15, block >> 8 & 15)?)
        };
        Some(Surface { at: address(r, first + 8), width, height, unit, layout })
    }

    /// Where the lines are in memory.
    fn lines(&self, from: usize, to: usize) -> Option<(u64, usize)> {
        let range = match &self.layout {
            Ok(layout) => layout.lines(from..to, 0)?,
            Err(pitch) => {
                (from < to && to <= self.height).then_some(())?;
                pitch.checked_mul(from)?..pitch.checked_mul(to - 1)?.checked_add(self.width * self.unit)?
            }
        };
        (range.len() <= MAX_SIZE).then_some((range.start as u64, range.len()))
    }

    fn read_line(&self, data: &[u8], start: usize, y: usize, out: &mut [u8]) {
        match &self.layout {
            Ok(layout) => layout.read_line(data, start, 0, y, 0, out),
            Err(pitch) => {
                if let Some(line) = data.get(y * pitch - start..y * pitch - start + out.len()) {
                    out.copy_from_slice(line);
                }
            }
        }
    }
}

/// The surfaces of a copy, as address and size.
pub fn places(r: &Registers) -> Option<[(u64, u64); 2]> {
    let place = |first: usize| {
        let surface = Surface::new(r, first)?;
        let (start, size) = surface.lines(0, surface.height)?;
        Some((surface.at + start, size as u64))
    };
    Some([place(SOURCE)?, place(TARGET)?])
}

/// A number with 32 bits after the point.
fn fixed(r: &Registers, at: usize) -> i64 {
    (r[at + 1] as i64) << 32 | r[at] as i64
}

/// Runs the blit. `None` if it touches memory that is not there or makes no sense.
pub fn launch(r: &Registers, host: &mut dyn Host) -> Option<()> {
    if drawn::copy(r, host) {
        return Some(());
    }
    let (source, target) = (Surface::new(r, SOURCE)?, Surface::new(r, TARGET)?);
    if source.unit != target.unit {
        return None;
    }
    let unit = source.unit;
    let place: [i64; 4] = std::array::from_fn(|i| r[PLACE + i] as i32 as i64);
    let (left, top) = (place[0].max(0), place[1].max(0));
    let right = (place[0] + place[2]).min(target.width as i64);
    let bottom = (place[1] + place[3]).min(target.height as i64);
    if left >= right || top >= bottom || source.width == 0 || source.height == 0 {
        return Some(());
    }
    let (dx, dy) = (fixed(r, STEP), fixed(r, STEP + 2));
    // Starts at the middle of the first pixel, unless the corner is asked for.
    let corner = r[FILTER] & 1 != 0;
    let begin = |at: usize, step: i64| fixed(r, at).saturating_add(if corner { 0 } else { step / 2 });
    let (x0, y0) = (begin(START, dx), begin(START + 2, dy));
    let of = |first: i64, step: i64, i: i64, side: usize| {
        let place = first.saturating_add(step.saturating_mul(i)) >> 32;
        place.clamp(0, side as i64 - 1) as usize
    };
    let columns: Vec<usize> = (left..right).map(|x| of(x0, dx, x - place[0], source.width)).collect();
    let rows: Vec<usize> = (top..bottom).map(|y| of(y0, dy, y - place[1], source.height)).collect();
    // Most blits only copy.
    let straight = columns.windows(2).all(|w| w[1] == w[0] + 1);

    let (first, last) = (*rows.iter().min()?, *rows.iter().max()?);
    let (start, size) = source.lines(first, last + 1)?;
    // Memory does not have what was drawn.
    let drawn = contents(host, source.at).filter(|d| d.unit == unit && d.width >= source.width && d.height > last);
    let mut from = Buffer::new(if drawn.is_some() { 0 } else { size });
    if drawn.is_none() {
        host.read(source.at + start, &mut from).then_some(())?;
    }
    let (to_start, to_size) = target.lines(top as usize, bottom as usize)?;
    let mut to = Buffer::new(to_size);
    host.read(target.at + to_start, &mut to).then_some(())?;

    let mut line = vec![0; source.width * unit];
    let mut out = vec![0; columns.len() * unit];
    let mut have = None;
    for (y, &row) in (top as usize..).zip(&rows) {
        if have != Some(row) {
            match &drawn {
                Some(drawn) => line.copy_from_slice(&drawn.line(row)[..source.width * unit]),
                None => source.read_line(&from, start as usize, row, &mut line),
            }
            have = Some(row);
            if straight {
                out.copy_from_slice(&line[columns[0] * unit..][..columns.len() * unit]);
            } else {
                for (pixel, &x) in out.chunks_exact_mut(unit).zip(&columns) {
                    pixel.copy_from_slice(&line[x * unit..][..unit]);
                }
            }
        }
        match &target.layout {
            Ok(layout) => layout.write_line(&mut to, to_start as usize, left as usize * unit, y, 0, &out),
            Err(pitch) => {
                let at = y * pitch - to_start as usize + left as usize * unit;
                to.get_mut(at..at + out.len())?.copy_from_slice(&out);
            }
        }
    }
    host.write(target.at + to_start, &to).then_some(())
}
