// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/constants.rs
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

//! Constant buffers as programs get them. Most stay the same for many draws and pictures, and most are far smaller than
//! what a program could read, so it takes much longer to copy them than to see that nothing changed.

use rustc_hash::FxHashMap;

use super::*;

struct Entry {
    data: Arc<Kept>,
    /// Tells of writes to where it comes from.
    watch: Option<u64>,
    /// How often in a row something wrote there. Then comparing is cheaper than watching.
    writes: u32,
    last_use: u64,
    /// The list of commands when it was right, and the writes of the GPU until then.
    right: (u64, u64),
}

#[derive(Default)]
pub(super) struct Constants {
    /// By address, how much is there, and how much the program can read.
    known: FxHashMap<(u64, u32, u32), Entry>,
    clock: u64,
    scratch: Vec<u8>,
}

impl Constants {
    /// `length` bytes from an address, followed by zeros up to `size`.
    pub fn get(&mut self, host: &mut dyn Host, list: u64, at: u64, length: u32, size: u32) -> Arc<Kept> {
        const SWEEP: u64 = 1 << 15;
        /// Writes in a row until it is no longer watched, and until it is again.
        const PATIENCE: u32 = 4;
        const PAUSE: u32 = 256;
        self.clock += 1;
        if self.clock % SWEEP == 0 {
            let clock = self.clock;
            self.known.retain(|_, e| clock - e.last_use < SWEEP);
        }
        let key = (at, length, size);
        let known = self.known.get_mut(&key);
        let right = (list, host.writes());
        if let Some(entry) = &known {
            if entry.right.0 == list && host.unwritten(at, length as usize, entry.right.1) {
                let entry = known.unwrap();
                entry.last_use = self.clock;
                entry.data.again();
                return entry.data.clone();
            }
            if host.unchanged(at, length as usize, entry.watch) {
                let entry = known.unwrap();
                (entry.writes, entry.last_use, entry.right) = (0, self.clock, right);
                entry.data.again();
                return entry.data.clone();
            }
        }
        let writes = known.as_ref().map_or(0, |e| (e.writes + 1) % PAUSE);
        // Before reading, so that nothing gets lost in between.
        renegadelog::count!("read constants", length);
        if writes < PATIENCE {
            renegadelog::count!("watch constants", length);
        }
        let watch = if writes < PATIENCE { host.watch(at, length as usize) } else { None };
        self.scratch.resize(length as usize, 0);
        if !host.read(at, &mut self.scratch) {
            self.scratch.fill(0);
        }
        if let Some(entry) = known {
            (entry.watch, entry.writes, entry.last_use, entry.right) = (watch, writes, self.clock, right);
            if entry.data[..length as usize] == self.scratch[..] {
                entry.data.again();
            } else {
                entry.data = padded(&self.scratch, size);
            }
            return entry.data.clone();
        }
        let data = padded(&self.scratch, size);
        self.known.insert(key, Entry { data: data.clone(), watch, writes, last_use: self.clock, right });
        data
    }
}

fn padded(data: &[u8], size: u32) -> Arc<Kept> {
    let mut all = Vec::with_capacity(size as usize);
    all.extend_from_slice(data);
    all.resize(size as usize, 0);
    Arc::new(all.into())
}

impl ThreeD {
    /// The constant buffers of a program, in the order of its bindings.
    pub(super) fn constants_for(&mut self, host: &mut dyn Host, program: &Program) -> Vec<Arc<Kept>> {
        let mut all = Vec::new();
        for binding in &program.bindings {
            if let Binding::Constants { stage, buffer, size } = *binding {
                all.push(self.constant(host, stage, buffer, size));
            }
        }
        all
    }
}
