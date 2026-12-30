// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/calls.rs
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

//! Supervisor calls that programs rarely make.

use renegadecpu::mem::PAGE_SIZE;

use crate::svc::{result, CURRENT_PROCESS};
use crate::{Process, State};

/// Waiting while a number of 64 bits is still the same.
pub const WAIT_IF_EQUAL_WIDE: u32 = 3;

impl Process {
    /// The result of a call, or `None` if it is not one of these.
    pub(crate) fn rare_call(&mut self, number: u16, x: &[u64; 8]) -> Option<u32> {
        /// What a process may not have any more of.
        const LIMIT_REACHED: u32 = 1 | 132 << 9;
        const NO_THREAD: u32 = 1 | 57 << 9;
        let own = |handle: u64| handle as u32 == CURRENT_PROCESS;
        Some(match number {
            // Which thread ran last, for reports about crashes.
            0x2e | 0x2f => NO_THREAD,
            // Services of its own, which only parts of the system offer.
            0x40 | 0x70 | 0x71 => LIMIT_REACHED,
            0x41..=0x44 | 0x72 => result::INVALID_HANDLE,
            // Memory for the system's use, and devices.
            0x48 | 0x49 | 0x53 | 0x55 => result::NOT_FOUND,
            // The memory of a process, which can only be this one.
            0x76 if own(x[2]) => self.query_memory(x[0], x[3]),
            0x74..=0x78 if !own(x[if number == 0x76 { 2 } else { 0 }]) && !own(x[1]) => result::INVALID_HANDLE,
            0x77 if [x[1], x[2], x[3]].iter().any(|v| v % PAGE_SIZE != 0) => result::INVALID_ADDRESS,
            0x77 => self.map_memory(x[1], x[2], x[3]),
            0x78 => self.unmap_memory(x[1], x[2], x[3]),
            _ => return None,
        })
    }

    pub(crate) fn wait_address_wide(&mut self, at: u64, value: u64, timeout: i64) -> u32 {
        const SIZE: u64 = 8;
        let Some(now) = self.mem.read(at).ok().map(u64::from_le_bytes).filter(|_| at % SIZE == 0) else {
            return result::INVALID_ADDRESS;
        };
        if now != value {
            return result::INVALID_STATE;
        }
        if timeout != 0 {
            self.block(State::WaitingAddress(at), Some(timeout));
        }
        result::TIMED_OUT
    }
}
