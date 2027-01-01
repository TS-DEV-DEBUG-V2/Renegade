// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/code.rs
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

//! Programs in guest memory, and whether they are still the same. Every draw asks that, and most never change.

use super::*;

pub(super) struct Code {
    bytes: Vec<u8>,
    /// Tells of writes since the last look.
    watch: Option<Watch>,
}

impl From<Vec<u8>> for Code {
    fn from(bytes: Vec<u8>) -> Code {
        Code { bytes, watch: None }
    }
}

impl Code {
    pub fn is_same(&mut self, host: &mut dyn Host, at: u64) -> bool {
        let size = self.bytes.len();
        if host.unchanged(at, size, self.watch) {
            return true;
        }
        // Before reading, so that nothing gets lost in between.
        renegadelog::count!("watch code", size);
        let watch = host.watch(at, size);
        let mut now = Buffer::new(size);
        let is_same = host.read(at, &mut now) && now[..] == self.bytes[..];
        self.watch = watch.filter(|_| is_same);
        is_same
    }
}
