// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/display/kept.rs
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

//! What the display knows about the program's pictures, for `crate::states`. The time goes on.

use super::*;

pub(crate) struct Kept {
    slots: Vec<Slot>,
    /// Without the pictures themselves, which are gone by then.
    queued: Vec<usize>,
    free_event: Option<Object>,
    vsync_event: Option<Object>,
    interval: u32,
}

impl Display {
    pub(crate) fn keep(&self) -> Kept {
        Kept {
            slots: self.slots.clone(),
            queued: self.queued.iter().map(|q| q.0).collect(),
            free_event: self.free_event,
            vsync_event: self.vsync_event,
            interval: self.interval,
        }
    }

    /// `lost` gives the number of a picture that will not be shown.
    pub(crate) fn go_back(&mut self, to: &Kept, mut lost: impl FnMut() -> u64) {
        self.slots = to.slots.clone();
        self.queued = to.queued.iter().map(|&slot| (slot, Some(lost()))).collect();
        (self.free_event, self.vsync_event, self.interval) = (to.free_event, to.vsync_event, to.interval);
        self.is_late = false;
    }
}
