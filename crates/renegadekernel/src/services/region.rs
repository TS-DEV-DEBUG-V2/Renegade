// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/region.rs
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

//! The language and region of the console, which most games follow without asking.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Codes in the order that the console numbers them in, and names that every font can show.
pub const LANGUAGES: [(&str, &str); 18] = [
    ("ja", "Japanese"),
    ("en-US", "English (US)"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("es", "Español"),
    ("zh-CN", "Chinese"),
    ("ko", "Korean"),
    ("nl", "Nederlands"),
    ("pt", "Português"),
    ("ru", "Русский"),
    ("zh-TW", "Chinese (Taiwan)"),
    ("en-GB", "English (UK)"),
    ("fr-CA", "Français (CA)"),
    ("es-419", "Español (LA)"),
    ("zh-Hans", "Chinese (simplified)"),
    ("zh-Hant", "Chinese (traditional)"),
    ("pt-BR", "Português (BR)"),
];

pub const REGIONS: [&str; 7] = ["Japan", "America", "Europe", "Australia", "Hong Kong, Taiwan", "Korea", "China"];

/// What a console has if nobody chose anything.
pub const ENGLISH: usize = 1;
pub const AMERICA: u32 = 1;

static LANGUAGE: AtomicUsize = AtomicUsize::new(ENGLISH);
static REGION: AtomicU32 = AtomicU32::new(AMERICA);

/// Counts for programs that are started from now on. Others already asked.
pub fn set_language(code: &str) {
    let known = LANGUAGES.iter().position(|l| l.0 == code);
    LANGUAGE.store(known.unwrap_or(ENGLISH), Ordering::Relaxed);
}

pub fn set_region(region: u32) {
    REGION.store(if (region as usize) < REGIONS.len() { region } else { AMERICA }, Ordering::Relaxed);
}

pub(super) fn region() -> u32 {
    REGION.load(Ordering::Relaxed)
}

/// The code of a language as programs get it.
pub(super) fn code(i: usize) -> [u8; 8] {
    let mut code = [0; 8];
    let name = LANGUAGES[i.min(LANGUAGES.len() - 1)].0.as_bytes();
    code[..name.len()].copy_from_slice(name);
    code
}

/// The one that was chosen.
pub(super) fn language() -> [u8; 8] {
    code(LANGUAGE.load(Ordering::Relaxed))
}

#[test]
fn unknown_languages_are_english() {
    set_language("de");
    assert_eq!(&language(), b"de\0\0\0\0\0\0");
    set_language("something");
    assert_eq!(&language(), b"en-US\0\0\0");
    assert_eq!(&code(100), b"pt-BR\0\0\0");
    set_region(9);
    assert_eq!(region(), AMERICA);
}
