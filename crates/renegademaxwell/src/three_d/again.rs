// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/again.rs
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

//! Many instances at once, see `reader::again`. Everything that is asked for each draw is only asked once, and what is new for
//! each instance is read in one go.

use super::*;

impl ThreeD {
    /// Adds up to this many instances to the draw that waits, as if each had been drawn on its own. Returns how many it were.
    /// The rest have to be drawn.
    pub fn repeat_many(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool, times: u32) -> u32 {
        if host.renderer().is_none() || feedback::is_on(r) {
            return 0;
        }
        let has_changes = self.storage.has_changes();
        let Some(last) = self.repeating.as_ref().filter(|l| l.goes_on(r, self.instance, indexed)) else { return 0 };
        let times = times.min(last.room());
        let attributes = last.attributes.clone();
        self.settle_for_draw(r, host, indexed);
        let end = self.instance.checked_add(1).and_then(|next| next.checked_add(times));
        let Some(end) = end.filter(|_| times != 0) else { return 0 };
        if !crate::counters::is_wanted(r, host) || self.left_out.leaves_out(r, host) {
            return 0;
        }
        if has_changes && !attributes.is_empty() {
            self.settle_streams(r, host, &attributes);
        }
        let Ok(rows) = rows::rows(r, host, &attributes, self.instance + 1..end, r[0x50e]) else { return 0 };
        let Some(last) = &mut self.repeating else { return 0 };
        self.instance += times;
        last.add(&rows, times);
        renegadelog::count!("instances at once", times);
        let count = if indexed { r[0x5f8] } else { r[0x35e] };
        (0..times).for_each(|_| self.counters.add(r, count));
        times
    }
}
