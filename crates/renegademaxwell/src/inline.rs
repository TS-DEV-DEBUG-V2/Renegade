// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/inline.rs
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

//! Uploading data that is inside the commands. The 3D and compute engines have this built in too.

use crate::tiling::Layout;
use crate::{address, Host, Registers};

const LINE_LENGTH: usize = 0x180 / 4;
const LINE_COUNT: usize = 0x184 / 4;
const OFFSET_OUT: usize = 0x188 / 4;
const PITCH_OUT: usize = 0x190 / 4;
const BLOCK_SIZE: usize = 0x194 / 4;
pub const LAUNCH: usize = 0x1b0 / 4;
pub const DATA: usize = 0x1b4 / 4;

const MAX_UPLOAD: usize = 1 << 26;

/// Where an upload that is launched with a value goes, as address and size.
pub fn target(r: &Registers, launch: u32) -> (u64, u64) {
    let at = address(r, OFFSET_OUT);
    let size = if launch & 1 != 0 {
        r[PITCH_OUT] as u64 * (r[LINE_COUNT] as u64).saturating_sub(1) + r[LINE_LENGTH] as u64
    } else {
        // Tiles are at most this much larger than what is in them.
        const BLOCK: u64 = 512 * 32;
        let [width, height, depth] = [1, 2, 3].map(|i| r[BLOCK_SIZE + i] as u64);
        width.next_multiple_of(64) * (height.next_multiple_of(256)) * depth.max(1).next_multiple_of(32) + BLOCK
    };
    (at, size)
}

/// An upload that waits for its data.
#[derive(Default)]
pub struct Upload {
    data: Vec<u8>,
    wanted: usize,
}

impl Upload {
    pub fn start(&mut self, r: &Registers) {
        let wanted = (r[LINE_LENGTH] as usize).saturating_mul(r[LINE_COUNT] as usize);
        self.data.clear();
        self.wanted = if wanted <= MAX_UPLOAD { wanted } else { 0 };
    }

    /// Takes the next word. `None` if the upload is over and its target is not there.
    pub fn push(&mut self, r: &Registers, host: &mut dyn Host, word: u32) -> Option<()> {
        if self.wanted == 0 {
            return Some(());
        }
        self.data.extend_from_slice(&word.to_le_bytes());
        if self.data.len() < self.wanted {
            return Some(());
        }
        let data = &self.data[..std::mem::take(&mut self.wanted)];
        let (at, line) = (address(r, OFFSET_OUT), r[LINE_LENGTH] as usize);
        if r[LAUNCH] & 1 != 0 {
            let pitch = r[PITCH_OUT] as u64;
            let mut lines = data.chunks_exact(line).enumerate();
            return lines.try_for_each(|(i, part)| host.write(at + i as u64 * pitch, part).then_some(()));
        }
        let [block, width, height, depth, z, x, y] = std::array::from_fn(|i| r[BLOCK_SIZE + i]);
        let layout = Layout::new(width as usize, height as usize, depth.max(1) as usize, block >> 4 & 15, block >> 8 & 15)?;
        let (x, y, z) = (x as usize, y as usize, z as usize);
        // Uploads are small, so each piece is written on its own.
        layout.lines(y..y.checked_add(data.len() / line)?, z)?;
        if x.checked_add(line)? > width as usize {
            return None;
        }
        let mut ok = true;
        for (i, part) in data.chunks_exact(line).enumerate() {
            layout.pieces(x..x + line, y + i, z, |to, from, len| {
                ok &= host.write(at + to as u64, &part[from..from + len]);
            });
        }
        ok.then_some(())
    }
}
