// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/data/made.rs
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

//! Data that is made here and has no files on the host.

use super::*;

impl Data {
    /// Files with these names and contents, all in one folder.
    pub fn made(contents: Vec<(String, Vec<u8>)>) -> Data {
        const SIBLING: usize = 1;
        const FIRST_FILE: usize = 3;
        let (mut folders, mut files) = (Table::new(1), Table::new(contents.len()));
        let root = folders.add(0, &[NOTHING; 3], "");
        let (mut parts, mut end, mut last) = (Vec::new(), 0u64, None);
        for (name, bytes) in contents {
            end = end.next_multiple_of(16);
            let size = bytes.len() as u64;
            let file = files.add(root, &[NOTHING, end as u32, (end >> 32) as u32, size as u32, (size >> 32) as u32], &name);
            match last.replace(file) {
                Some(last) => files.set(last, SIBLING, file),
                None => folders.set(root, FIRST_FILE, file),
            }
            if size != 0 {
                parts.push((DATA_START + end, size, Content::Bytes(bytes)));
            }
            end += size;
        }
        Data::finished(folders, files, parts, end)
    }
}
