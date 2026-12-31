// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/surface.rs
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

//! Pictures in the memory of programs, line after line or in the blocks of the GPU.

use renegademaxwell::tiling::Layout;

use crate::planes::Picture;
use crate::{load, Memory};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Lines,
    /// With the logarithm of how many rows of 8 lines are in a block.
    Blocks(u32),
}

impl Kind {
    /// How many lines are together in memory.
    pub fn lines(&self) -> usize {
        match self {
            Kind::Lines => 1,
            Kind::Blocks(log2) => 8 << log2.min(&5),
        }
    }
}

/// A surface that lines can be read from, by several threads at once.
pub struct Loaded {
    pub pitch: usize,
    height: usize,
    layout: Option<Layout>,
    data: Vec<u8>,
}

impl Loaded {
    /// Lines below the last one are as that one.
    #[inline(always)]
    pub fn line(&self, y: usize, out: &mut [u8]) {
        let y = y.min(self.height - 1);
        match &self.layout {
            Some(layout) => layout.read_line(&self.data, 0, 0, y, 0, out),
            None => out.copy_from_slice(&self.data[y * self.pitch..][..out.len()]),
        }
    }
}

/// Some lines of a surface that are being made. They are together in memory.
pub struct Part {
    at: u64,
    pitch: usize,
    layout: Option<Layout>,
    data: Vec<u8>,
}

impl Part {
    /// Lines are counted from the first one of this part.
    #[inline(always)]
    pub fn put(&mut self, y: usize, line: &[u8]) {
        match &self.layout {
            Some(layout) => layout.write_line(&mut self.data, 0, 0, y, 0, line),
            None => self.data[y * self.pitch..][..line.len()].copy_from_slice(line),
        }
    }

    pub fn finish(self, memory: &dyn Memory) -> Option<()> {
        memory.write(self.at, &self.data).then_some(())
    }
}

/// One plane of a picture.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub at: u64,
    /// Bytes from line to line.
    pub pitch: usize,
    pub height: usize,
    pub kind: Kind,
}

impl Surface {
    fn layout(&self) -> Option<Layout> {
        match self.kind {
            Kind::Lines => None,
            Kind::Blocks(log2) => Layout::new(self.pitch, self.height, 1, log2, 0),
        }
    }

    /// Its size in memory, or `None` if there is no such surface.
    fn size(&self) -> Option<usize> {
        match self.kind {
            Kind::Lines => self.pitch.checked_mul(self.height).filter(|&s| s != 0),
            Kind::Blocks(_) => self.layout().map(|l| l.size()),
        }
    }

    /// All of it as it is in memory.
    pub fn load(&self, memory: &dyn Memory) -> Option<Loaded> {
        Some(Loaded { pitch: self.pitch, height: self.height, layout: self.layout(), data: load(memory, self.at, self.size()?)? })
    }

    /// All lines, one after the other.
    pub fn read(&self, memory: &dyn Memory) -> Option<Vec<u8>> {
        let loaded = self.load(memory)?;
        let mut out = vec![0; self.pitch * self.height];
        out.chunks_exact_mut(self.pitch).enumerate().for_each(|(y, line)| loaded.line(y, line));
        Some(out)
    }

    /// The lines from one to another, where the first one begins a row of blocks. What is right of `width` is kept if there
    /// is much of it.
    pub fn part(&self, from: usize, to: usize, width: usize, memory: &dyn Memory) -> Option<Part> {
        const SMALL: usize = 64;
        let before = Surface { height: from, ..*self };
        let part = Surface { height: to - from, ..*self };
        let at = self.at + if from == 0 { 0 } else { before.size()? as u64 };
        let size = part.size()?;
        let data = if width.next_multiple_of(SMALL) >= self.pitch { vec![0; size] } else { load(memory, at, size)? };
        Some(Part { at, pitch: self.pitch, layout: part.layout(), data })
    }

    /// `line` writes each line into what it is given, which is `width` long and zero before. What is right of that stays.
    pub fn write(&self, memory: &dyn Memory, width: usize, mut line: impl FnMut(usize, &mut [u8])) -> Option<()> {
        let width = width.min(self.pitch);
        let mut one = vec![0; width];
        let mut part = self.part(0, self.height, width, memory)?;
        for y in 0..self.height {
            one.fill(0);
            line(y, &mut one);
            part.put(y, &one);
        }
        part.finish(memory)
    }
}

/// Where a decoded picture goes.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub luma: u64,
    pub chroma: u64,
    pub pitch: usize,
    pub kind: Kind,
}

impl Target {
    pub fn store(&self, memory: &dyn Memory, picture: &Picture) -> Option<()> {
        let pitch = self.pitch.max(picture.line_size());
        let surface = |at, height| Surface { at, pitch, height, kind: self.kind };
        let size = picture.line_size();
        surface(self.luma, picture.height).write(memory, size, |y, out| picture.luma(y, out))?;
        surface(self.chroma, picture.height.div_ceil(2)).write(memory, size, |y, out| picture.chroma(y, out))
    }
}

/// Some memory, for tests.
#[cfg(test)]
pub struct Some8(pub std::sync::Mutex<Vec<u8>>);

#[cfg(test)]
impl Memory for Some8 {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.0.lock().unwrap().get(at as usize..at as usize + out.len()).map(|d| out.copy_from_slice(d)).is_some()
    }

    fn write(&self, at: u64, data: &[u8]) -> bool {
        self.0.lock().unwrap().get_mut(at as usize..at as usize + data.len()).map(|d| d.copy_from_slice(data)).is_some()
    }
}

#[test]
fn surfaces_come_back() {
    let memory = Some8(vec![0; 1 << 16].into());
    for kind in [Kind::Lines, Kind::Blocks(0), Kind::Blocks(1), Kind::Blocks(2)] {
        memory.0.lock().unwrap().fill(0xee);
        let surface = Surface { at: 0x100, pitch: 128, height: 30, kind };
        surface.write(&memory, 60, |y, out| out.iter_mut().enumerate().for_each(|(x, o)| *o = (x + y * 3) as u8)).unwrap();
        let lines = surface.read(&memory).unwrap();
        assert_eq!((lines[59], lines[128 * 29 + 5], lines[64]), (59, 92, 0xee), "{kind:?}");
    }
    let outside = Surface { at: 0xff00, pitch: 128, height: 30, kind: Kind::Lines };
    assert!(outside.read(&memory).is_none());
}
