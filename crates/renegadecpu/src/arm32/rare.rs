// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/arm32/rare.rs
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


//! Instructions that ARM64 has nothing like, and that programs hardly use. The interpreter does them.

use super::op::Op;
use crate::mem::Memory;
use crate::{Cpu, Stop};

const PARALLEL: u32 = 1;
const SELECT: u32 = 2;
const DIFFERENCES: u32 = 3;
const SET_BYTES: u32 = 4;

fn pack(what: u32, rd: u8, rn: u8, rm: u8, more: u32) -> u32 {
    what << 22 | more << 12 | (rm as u32) << 8 | (rn as u32) << 4 | rd as u32
}

/// An instruction that does not exist in ARM64, for `execute`.
pub(super) fn word(op: Op) -> u32 {
    match op {
        Op::Parallel { kind, what, rd, rn, rm } => pack(PARALLEL, rd, rn, rm, (kind as u32) << 4 | what as u32),
        Op::SelectBytes { rd, rn, rm } => pack(SELECT, rd, rn, rm, 0),
        Op::Differences { rd, rn, rm, ra } => pack(DIFFERENCES, rd, rn, rm, ra.unwrap_or(15) as u32),
        _ => unreachable!(),
    }
}

/// Takes the flags of the bytes from a status.
pub(super) fn set_bytes(rn: u8) -> u32 {
    (rn as u32) << 12 | SET_BYTES << 22
}

pub(crate) fn execute(cpu: &mut Cpu, mem: &Memory, w: u32) -> Result<(), Stop> {
    let r = |at: u32| cpu.x[(w >> at & 15) as usize] as u32;
    let (n, m) = (r(4), r(8));
    let result = match w >> 22 {
        PARALLEL => {
            let (result, bytes) = parallel(w >> 16 & 7, w >> 12 & 7, n, m);
            if let Some(bytes) = bytes {
                cpu.bytes = bytes;
            }
            result
        }
        SELECT => (0..4).fold(0, |all, i| all | (if cpu.bytes >> i & 1 != 0 { n } else { m }) & 0xff << (i * 8)),
        DIFFERENCES => {
            let more = if w >> 12 & 15 == 15 { 0 } else { r(12) };
            let pairs = n.to_le_bytes().into_iter().zip(m.to_le_bytes());
            pairs.fold(more, |all, (a, b)| all.wrapping_add(a.abs_diff(b) as u32))
        }
        SET_BYTES => {
            cpu.bytes = (cpu.x[(w >> 12 & 31) as usize] >> 16) as u8 & 15;
            return Ok(());
        }
        // The instruction of the guest says more than that there is none for it here.
        _ => return Err(Stop::Undefined(mem.read(cpu.guest_pc()).map_or(w, u32::from_le_bytes))),
    };
    cpu.x[(w & 15) as usize] = result as u64;
    Ok(())
}

/// Sums and differences of parts. The plain ones also say for each byte whether it did not go below zero, or, without
/// signs, whether it went over.
fn parallel(kind: u32, what: u32, n: u32, m: u32) -> (u32, Option<u8>) {
    let (is_signed, how) = (kind < 3, kind % 3);
    let width = if matches!(what, 4 | 7) { 8 } else { 16 };
    let mask = (1u32 << width) - 1;
    let lane = |v: u32, i: u32| {
        let v = v >> (i * width) & mask;
        if is_signed { (v << (32 - width)) as i32 >> (32 - width) } else { v as i32 }
    };
    let (mut result, mut bytes) = (0, 0);
    for i in 0..32 / width {
        // The crossed ones take the other half of the second register, and do something else for each half.
        let (other, sub) = match what {
            0 | 4 => (i, false),
            1 => (i ^ 1, i == 0),
            2 => (i ^ 1, i == 1),
            _ => (i, true),
        };
        let (a, b) = (lane(n, i), lane(m, other));
        let v = if sub { a - b } else { a + b };
        let over = if is_signed || sub { v >= 0 } else { v as u32 > mask };
        if over {
            bytes |= if width == 8 { 1 } else { 3 } << (i * width / 8);
        }
        let v = match how {
            0 => v,
            1 if is_signed => v.clamp(-(1 << (width - 1)), (1 << (width - 1)) - 1),
            1 => v.clamp(0, mask as i32),
            _ => v >> 1,
        };
        result |= (v as u32 & mask) << (i * width);
    }
    (result, (how == 0).then_some(bytes))
}

#[cfg(test)]
mod tests {
    use super::parallel;

    #[test]
    fn parts_are_added_by_themselves() {
        // Signed halves, which wrap.
        assert_eq!(parallel(0, 0, 0x7fff_0001, 0x0001_0002), (0x8000_0003, Some(15)));
        // Saturated ones do not.
        assert_eq!(parallel(1, 0, 0x7fff_0001, 0x0001_0002), (0x7fff_0003, None));
        // Bytes without signs say which ones went over.
        assert_eq!(parallel(3, 4, 0xff01_ff01, 0x0101_0101), (0x0002_0002, Some(0b1010)));
        // Differences of them say which ones did not go below zero.
        assert_eq!(parallel(3, 7, 0x0503_0201, 0x0104_0201), (0x04ff_0000, Some(0b1011)));
        // Halved.
        assert_eq!(parallel(5, 4, 0xff00_0000, 0xff00_0002), (0xff00_0001, None));
        // The lower half is a difference, and the upper one a sum.
        assert_eq!(parallel(0, 1, 0x0005_0009, 0x0001_0002), (0x0007_0008, Some(15)));
    }
}
