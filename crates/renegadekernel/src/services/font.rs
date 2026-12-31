// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/font.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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

//! `pl:u`: the shared system font. The console's own is not free to use, so a font of the host takes its place.

use renegadecpu::mem::Shared;

use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{Object, Process};

const SHARED_SIZE: u64 = 0x110_0000;
/// Standard, two for simplified Chinese, traditional Chinese, Korean and symbols.
const FONTS: u32 = 6;
const SYMBOLS: u32 = 5;
const OFFSET: u32 = 8;
const LOADED: u32 = 1;
const NO_FONT: u32 = 100 | 1 << 9;

const CANDIDATES: [&str; 7] = [
    "C:/Windows/Fonts/segoeui.ttf",
    "C:/Windows/Fonts/arial.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
];

/// What is before each font: a mark, and its size in the console's own way. Programs may look at both.
fn header(size: usize) -> [u8; OFFSET as usize] {
    const MARK: u32 = 0x7f9a_0218;
    const HIDES_SIZE: u32 = 0x4962_1806;
    let mut out = [0; OFFSET as usize];
    out[..4].copy_from_slice(&MARK.to_be_bytes());
    out[4..].copy_from_slice(&(size as u32 ^ HIDES_SIZE).to_be_bytes());
    out
}

/// Where the fonts are.
#[derive(Clone, Copy)]
pub struct Fonts {
    /// Index of the shared memory.
    shared: usize,
    /// Start and size of the one for text and the one for symbols.
    text: (u32, u32),
    symbols: (u32, u32),
}

impl Fonts {
    fn get(&self, kind: u32) -> (u32, u32) {
        if kind == SYMBOLS { self.symbols } else { self.text }
    }
}

fn load(p: &mut Process) -> Result<Fonts, u32> {
    if let Some(font) = p.system.font {
        return Ok(font);
    }
    let symbols = super::symbols::font();
    let fits = |data: &Vec<u8>| (data.len() + symbols.len()) as u64 + 2 * OFFSET as u64 + 8 <= SHARED_SIZE;
    let Some(data) = CANDIDATES.iter().filter_map(|path| std::fs::read(path).ok()).find(fits) else {
        renegadelog::warn!(Service, "No usable font was found on this computer");
        return Err(NO_FONT);
    };
    let shared = Shared::new(SHARED_SIZE);
    shared.write(0, &header(data.len()));
    shared.write(OFFSET as usize, &data);
    let after = (OFFSET as usize + data.len()).next_multiple_of(8) + OFFSET as usize;
    shared.write(after - OFFSET as usize, &header(symbols.len()));
    shared.write(after, &symbols);
    p.shared.push(shared);
    Ok(*p.system.font.insert(Fonts {
        shared: p.shared.len() - 1,
        text: (OFFSET, data.len() as u32),
        symbols: (after as u32, symbols.len() as u32),
    }))
}

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    let fonts = load(p)?;
    match request.command {
        0 => {}
        1 => reply.u32(LOADED),
        2 => reply.u32(fonts.get(request.u32(0)).1),
        3 => reply.u32(fonts.get(request.u32(0)).0),
        4 => reply.copy(Object::Shared(fonts.shared)),
        5 | 6 => {
            let mut count = FONTS;
            let (mut kinds, mut offsets, mut sizes) = (Vec::new(), Vec::new(), Vec::new());
            for i in 0..3 {
                count = count.min((request.output(i).1 / 4) as u32);
            }
            for kind in 0..count {
                kinds.extend_from_slice(&kind.to_le_bytes());
                let (offset, size) = fonts.get(kind);
                offsets.extend_from_slice(&offset.to_le_bytes());
                sizes.extend_from_slice(&size.to_le_bytes());
            }
            for (i, list) in [kinds, offsets, sizes].iter().enumerate() {
                p.mem.write_bytes(request.output(i).0, list).map_err(|_| result::INVALID_ADDRESS)?;
            }
            reply.u8(1);
            reply.u32(count);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}
