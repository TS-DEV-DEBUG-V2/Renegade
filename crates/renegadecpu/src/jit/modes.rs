// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/modes.rs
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

//! How the host counts while compiled code runs. Guests may ask for numbers near zero to become zero, and for one kind of
//! NaN. Hosts can do the first, and NaNs take the slow path anyway, so compiled code also works then. The slow path knows
//! about both.

use std::arch::asm;

/// Bits of the guest's FPCR.
const DEFAULT_NAN: u32 = 1 << 25;
const FLUSH_TO_ZERO: u32 = 1 << 24;
/// Blocks work with these. Anything else, like another way to round, needs the interpreter.
pub const FAST: u32 = DEFAULT_NAN | FLUSH_TO_ZERO;

/// Applies the guest's settings, or the usual ones for 0.
pub fn set(fpcr: u32) {
    const USUAL: u32 = 0x1f80;
    const RESULTS_TO_ZERO: u32 = 1 << 15;
    const OPERANDS_TO_ZERO: u32 = 1 << 6;
    let flushes = fpcr & !FAST == 0 && fpcr & FLUSH_TO_ZERO != 0;
    let mode = if flushes { USUAL | RESULTS_TO_ZERO | OPERANDS_TO_ZERO } else { USUAL };
    // SAFETY: all exceptions stay masked.
    unsafe { asm!("ldmxcsr [{}]", in(reg) &mode, options(nostack, readonly)) }
}
