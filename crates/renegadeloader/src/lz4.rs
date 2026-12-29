// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/lz4.rs
//   Part of: renegadeloader - opening homebrew and games that are already decrypted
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

//! LZ4 block decompression.

/// Decompresses to exactly `size` bytes, or returns `None` if the block is damaged.
pub fn decompress(src: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(size);
    let mut at = 0;
    loop {
        let token = *src.get(at)?;
        at += 1;
        let literals = length(src, &mut at, token >> 4)?;
        out.extend_from_slice(src.get(at..at.checked_add(literals)?)?);
        at += literals;
        if out.len() > size {
            return None;
        }
        if at == src.len() {
            // The last sequence has literals only.
            return (out.len() == size).then_some(out);
        }
        let distance = u16::from_le_bytes([*src.get(at)?, *src.get(at + 1)?]) as usize;
        at += 2;
        let count = length(src, &mut at, token & 15)?.checked_add(4)?;
        if distance == 0 || distance > out.len() || count > size - out.len() {
            return None;
        }
        let from = out.len() - distance;
        if distance >= count {
            out.extend_from_within(from..from + count);
        } else {
            // The match overlaps its own output, which repeats it.
            for i in from..from + count {
                out.push(out[i]);
            }
        }
    }
}

fn length(src: &[u8], at: &mut usize, nibble: u8) -> Option<usize> {
    let mut len = nibble as usize;
    if nibble == 15 {
        loop {
            let byte = *src.get(*at)?;
            *at += 1;
            len = len.checked_add(byte as usize)?;
            if byte != 255 {
                break;
            }
        }
    }
    Some(len)
}
