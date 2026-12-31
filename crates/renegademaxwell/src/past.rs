// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/kept.rs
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

//! What a channel knows, to go back to later. Everything that only makes it faster stays, as it notices changes itself.

use super::{three_d, Channel, Class, Host, Registers};

struct Engine {
    class: Class,
    registers: Box<Registers>,
    three_d: three_d::Past,
}

/// The state of a channel at some time.
pub struct Past {
    host: [u32; 0x40],
    engines: Vec<Engine>,
}

impl Channel {
    /// Puts all results in memory, and gives a copy of what is left.
    pub fn keep(&mut self, host: &mut dyn Host) -> Past {
        self.release(host);
        self.finish(host);
        self.complete(host);
        let engine = |e: &super::Engine| Engine { class: e.class, registers: e.registers.clone(), three_d: e.three_d.keep() };
        Past { host: self.host, engines: self.engines.iter().map(engine).collect() }
    }

    /// Goes back to it, or to the start if there was nothing yet.
    pub fn go_back(&mut self, host: &mut dyn Host, to: Option<&Past>) {
        self.release(host);
        self.finish(host);
        self.complete(host);
        let new;
        let to = match to {
            Some(kept) => kept,
            None => {
                new = Channel::default().keep(host);
                &new
            }
        };
        self.host = to.host;
        for (engine, kept) in self.engines.iter_mut().zip(&to.engines) {
            engine.class = kept.class;
            engine.registers.copy_from_slice(&kept.registers);
            engine.upload = Default::default();
            engine.three_d.go_back(&kept.three_d);
        }
    }
}
