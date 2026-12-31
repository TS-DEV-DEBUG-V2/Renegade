// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/lib.rs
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

//! Films: the parts of the chip that decode them and convert their pictures. Programs give them the same work as on the
//! console, which is lists of commands with structures in memory. The decoding itself is done by crates for each codec.

mod bits;
pub mod commands;
mod fields;
mod h264;
mod h265;
mod nvdec;
mod planes;
mod registers;
pub mod surface;
mod vic;
mod vp8;
mod vp9;

pub use nvdec::Nvdec;
pub use vic::Vic;

/// The memory of the program, by the addresses that these parts see. Several threads use it at once.
pub trait Memory: Sync {
    /// Whether all of it is there. Otherwise, some of `out` may be left as it was.
    fn read(&self, at: u64, out: &mut [u8]) -> bool;
    fn write(&self, at: u64, data: &[u8]) -> bool;
}

/// Reads as much as asked for, or nothing.
fn load(memory: &dyn Memory, at: u64, size: usize) -> Option<Vec<u8>> {
    /// More than any film needs for a picture.
    const MOST: usize = 64 << 20;
    if size > MOST {
        return None;
    }
    let mut data = vec![0; size];
    memory.read(at, &mut data).then_some(data)
}
