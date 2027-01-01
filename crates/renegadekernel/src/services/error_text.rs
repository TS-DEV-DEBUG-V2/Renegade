// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/error_text.rs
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


//! Error messages that programs let the system show. They come with a number, and some with a text.

use super::library::u32_at;

/// What is wrong, in the words of the program where it has some.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Trouble {
    /// As consoles write it, like `2168-0002`.
    pub code: String,
    pub text: String,
    /// More to read for who wants to know.
    pub details: String,
}

const COMMON: u8 = 0;
const SYSTEM: u8 = 1;
const APPLICATION: u8 = 2;
const RECORD: u8 = 5;

fn text_at(data: &[u8], at: usize) -> String {
    const SIZE: usize = 0x800;
    let bytes = data.get(at..data.len().min(at + SIZE)).unwrap_or(&[]);
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

/// A result of the system as consoles show it: who it is from, and what it is.
pub(super) fn code_of(result: u32) -> String {
    format!("{:04}-{:04}", 2000 + (result & 0x1ff), result >> 9 & 0x1fff)
}

fn pair(category: u32, number: u32) -> String {
    format!("{category:04}-{number:04}")
}

pub(super) fn read(data: &[u8]) -> Trouble {
    // Common ones have a result if this says so, and both halves of the code otherwise.
    const HAS_RESULT: usize = 0x6;
    let halves = |at| pair(u32_at(data, at), u32_at(data, at + 4));
    let is_set = |at: usize| data.get(at).is_some_and(|&b| b != 0);
    let kind = data.first().copied().unwrap_or(COMMON);
    let (code, text, details) = match kind {
        SYSTEM => (halves(0x08), text_at(data, 0x18), text_at(data, 0x818)),
        APPLICATION => (u32_at(data, 0x08).to_string(), text_at(data, 0x14), text_at(data, 0x814)),
        RECORD => (halves(0x08), String::new(), String::new()),
        _ if is_set(HAS_RESULT) || u32_at(data, 0x08) == 0 => (code_of(u32_at(data, 0x10)), String::new(), String::new()),
        _ => (halves(0x08), String::new(), String::new()),
    };
    Trouble { code, text, details }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_have_their_text_and_number() {
        let mut data = vec![0; 0x1014];
        data[0] = APPLICATION;
        data[0x08] = 42;
        data[0x14..0x1c].copy_from_slice(b"No room\n");
        data[0x814..0x818].copy_from_slice(b"More");
        let expected = Trouble { code: "42".into(), text: "No room".into(), details: "More".into() };
        assert_eq!(read(&data), expected);
        let mut data = vec![0; 0x18];
        data[0x10..0x14].copy_from_slice(&(2u32 | 1 << 9).to_le_bytes());
        assert_eq!(read(&data).code, "2002-0001");
        data[0x08..0x0c].copy_from_slice(&2110u32.to_le_bytes());
        data[0x0c] = 15;
        assert_eq!(read(&data).code, "2110-0015");
        assert_eq!(read(&[]).code, "2000-0000");
    }
}
