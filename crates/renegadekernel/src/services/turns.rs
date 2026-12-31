// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/turns.rs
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

//! When a picture takes its turn on the screen before the GPU is done with it. On the console the screen then already lets
//! go of the one before, and the program draws on that while the GPU still works. Programs with only two buffers would do
//! everything one after the other without this, and be half as fast.

use super::display::SlotState;
use crate::Process;

impl Process {
    /// Looks whether the next picture could be on the screen now, if it was finished. If so, it will be shown once it is,
    /// and what is there now goes back to the program. What the window shows is a copy.
    pub(super) fn take_turn(&mut self) {
        let display = &mut self.system.display;
        if display.queued.is_empty() || !display.schedule.is_due() {
            return;
        }
        display.is_late = true;
        let mut is_any = false;
        for slot in display.slots.iter_mut().filter(|s| s.state == SlotState::Shown) {
            slot.state = SlotState::Free;
            is_any = true;
        }
        if is_any {
            self.tell_of_free_buffers();
        }
    }
}
