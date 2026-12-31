// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/mods/pchtxt.rs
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

//! Patches as text. They name the build they are for, and have groups of lines with a place and the new bytes, which are
//! turned on or off by the line before them.

pub struct Text {
    /// The build that it is for, as it is written.
    pub build: String,
    /// The places, counted from the start of the file's header, and the new bytes.
    pub patches: Vec<(usize, Vec<u8>)>,
}

/// The text without a comment, which can also stand inside of quotes without being one.
fn without_comment(line: &str) -> &str {
    let mut is_quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => is_quoted = !is_quoted,
            '/' if !is_quoted && line[i..].starts_with("//") => return &line[..i],
            _ => {}
        }
    }
    line
}

fn number(text: &str) -> Option<i64> {
    let (sign, text) = text.strip_prefix('-').map_or((1, text), |t| (-1, t));
    let value = match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(digits) => i64::from_str_radix(digits, 16),
        None => text.parse(),
    };
    value.ok().map(|v| v * sign)
}

fn bytes(text: &str) -> Option<Vec<u8>> {
    if let Some(quoted) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        let mut out = Vec::new();
        let mut all = quoted.chars();
        while let Some(c) = all.next() {
            let c = match c {
                '\\' => match all.next()? {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '0' => '\0',
                    other => other,
                },
                c => c,
            };
            out.extend(c.encode_utf8(&mut [0; 4]).bytes());
        }
        // Texts of programs end with a zero.
        out.push(0);
        return Some(out);
    }
    let digits: Vec<u8> = text.chars().filter(|c| !c.is_whitespace()).map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    (!digits.is_empty() && digits.len() % 2 == 0).then(|| digits.chunks_exact(2).map(|d| d[0] << 4 | d[1]).collect())
}

/// Reads all patches that are turned on. The number of a line that makes no sense is the error.
pub fn read(text: &str) -> Result<Vec<Text>, usize> {
    let mut found: Vec<Text> = Vec::new();
    let (mut is_on, mut is_turned, mut shift) = (true, false, 0);
    for (i, line) in text.lines().enumerate() {
        let line = without_comment(line).trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(word) = line.strip_prefix('@') {
            let word = word.trim();
            let lower = word.to_ascii_lowercase();
            if let Some(build) = lower.strip_prefix("nsobid-").or(lower.strip_prefix("nrobid-")) {
                found.push(Text { build: build.trim().to_string(), patches: Vec::new() });
                (shift, is_on) = (0, true);
            } else if let Some(flag) = lower.strip_prefix("flag") {
                if let Some(value) = flag.trim().strip_prefix("offset_shift") {
                    shift = number(value.trim()).ok_or(i + 1)?;
                }
            } else {
                match lower.split_whitespace().next().unwrap_or("") {
                    "enabled" => is_on = true,
                    "disabled" => is_on = false,
                    "stop" => break,
                    "little-endian" => is_turned = true,
                    "big-endian" => is_turned = false,
                    // Names of groups and the like.
                    _ => {}
                }
            }
            continue;
        }
        // Everything else is a place with its bytes, or the title before the first build.
        let Some(last) = found.last_mut().filter(|_| is_on) else { continue };
        let (at, new) = line.split_once(char::is_whitespace).ok_or(i + 1)?;
        let at = i64::from_str_radix(at.trim_start_matches("0x"), 16).map_err(|_| i + 1)?;
        let at = at.checked_add(shift).and_then(|at| usize::try_from(at).ok()).ok_or(i + 1)?;
        let mut new = bytes(new.trim()).ok_or(i + 1)?;
        if is_turned && !line.ends_with('"') {
            new.reverse();
        }
        last.patches.push((at, new));
    }
    Ok(found)
}

#[test]
fn only_what_is_turned_on_is_read() {
    let text = "A title that means nothing\n@nsobid-ABCDEF01\n@flag print_values\n@flag offset_shift 0x100\n// a comment\n\
                @enabled\n00000010 1F2003D5 // nop\n20 \"a // b\\n\"\n@disabled\n00000030 00\n@enabled\n@little-endian\n40 01020304\n\
                @stop\nnonsense";
    let all = read(text).unwrap();
    assert_eq!((all.len(), all[0].build.as_str()), (1, "abcdef01"));
    let wanted = [(0x110, vec![0x1f, 0x20, 0x03, 0xd5]), (0x120, b"a // b\n\0".to_vec()), (0x140, vec![4, 3, 2, 1])];
    assert_eq!(all[0].patches, wanted);
    assert_eq!(read("@nsobid-00\n12 xyz").err(), Some(2));
}
