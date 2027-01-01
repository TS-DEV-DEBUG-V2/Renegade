// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/streams.rs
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

//! Which vertex buffers only have what is in guest memory. Hardly any shader writes vertices, and draws that follow each
//! other often have the same buffers with other numbers.

use super::*;

const BUFFERS: usize = 32;

/// Start and end of a buffer that no shader wrote to, with the news and the list of commands at that time.
#[derive(Default)]
pub(super) struct Streams([(u64, u64, u64, u64); BUFFERS]);

impl ThreeD {
    /// Whether nothing in a vertex buffer is only known to the renderer. `false` if that takes a closer look.
    pub(super) fn is_clean_stream(&mut self, host: &dyn Host, buffer: usize, start: u64, end: u64) -> bool {
        let key = (start, end, self.storage.news(), self.list);
        if self.streams.0[buffer % BUFFERS] == key {
            return true;
        }
        let size = end.saturating_sub(start);
        let is_clean = host.locate(start).is_some_and(|place| !self.storage.may_touch(place, start, size));
        if is_clean {
            self.streams.0[buffer % BUFFERS] = key;
        }
        is_clean
    }
}
