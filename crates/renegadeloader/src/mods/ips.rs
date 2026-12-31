// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/mods/ips.rs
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

//! Patches in the IPS and IPS32 formats: lists of places and the bytes that go there.

/// The places, counted from the start of the file's header, and the new bytes. `None` if it is not such a patch.
pub fn read(file: &[u8]) -> Option<Vec<(usize, Vec<u8>)>> {
    let (mut rest, wide, end): (_, usize, &[u8]) = match file {
        [b'P', b'A', b'T', b'C', b'H', rest @ ..] => (rest, 3, b"EOF"),
        [b'I', b'P', b'S', b'3', b'2', rest @ ..] => (rest, 4, b"EEOF"),
        _ => return None,
    };
    let number = |bytes: &[u8]| bytes.iter().fold(0usize, |v, &b| v << 8 | b as usize);
    let mut found = Vec::new();
    loop {
        // Some files have something more after the end.
        if rest.get(..wide)? == end {
            return Some(found);
        }
        let at = number(&rest[..wide]);
        let size = number(rest.get(wide..wide + 2)?);
        rest = &rest[wide + 2..];
        if size == 0 {
            // One byte many times.
            found.push((at, vec![*rest.get(2)?; number(&rest[..2])]));
            rest = &rest[3..];
        } else {
            found.push((at, rest.get(..size)?.to_vec()));
            rest = &rest[size..];
        }
    }
}

#[test]
fn both_kinds_are_read() {
    let small = b"PATCH\x00\x01\x02\x00\x03abc\x00\x02\x00\x00\x00\x00\x04zEOF";
    assert_eq!(read(small), Some(vec![(0x102, b"abc".to_vec()), (0x200, b"zzzz".to_vec())]));
    let large = b"IPS32\x01\x00\x00\x10\x00\x01xEEOF";
    assert_eq!(read(large), Some(vec![(0x0100_0010, b"x".to_vec())]));
    for end in 0..small.len() {
        assert_eq!(read(&small[..end]), None);
    }
}
