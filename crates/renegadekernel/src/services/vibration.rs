// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/vibration.rs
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

//! The motors in both sides of the controller.

use crate::ipc::{Reply, Request};
use crate::svc::result;
use crate::Process;

/// How strong the motors run, from 0 to 1.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Vibration {
    /// The deep part, which is felt as shaking.
    pub low: f32,
    /// The high part, which is more of a buzz.
    pub high: f32,
}

/// Strength and frequency of the low and of the high part, as the program gave them.
#[derive(Clone, Copy)]
struct Value([f32; 4]);

/// The motors on the left and on the right.
pub struct Motors([Value; 2]);

impl Default for Motors {
    fn default() -> Motors {
        Motors([Value([0.0, 160.0, 0.0, 320.0]); 2])
    }
}

const VALUE_SIZE: usize = 16;

/// The third byte of a handle is the side.
fn side(handle: u32) -> usize {
    (handle >> 16 & 1) as usize
}

impl Motors {
    fn set(&mut self, handle: u32, bytes: &[u8]) {
        let value = std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|b| bytes[i * 4 + b])));
        self.0[side(handle)] = Value(value);
    }

    /// Both sides together, as most gamepads have a motor for each part, not for each side.
    pub(super) fn felt(&self) -> Vibration {
        let most = |part: usize| {
            // What is not a number is no strength.
            self.0.iter().map(|v| v.0[part]).filter(|v| v.is_finite()).fold(0.0, f32::max).min(1.0)
        };
        Vibration { low: most(0), high: most(2) }
    }
}

/// `SendVibrationValue`.
pub(super) fn send(p: &mut Process, request: &Request) -> Result<(), u32> {
    let bytes = request.data.get(4..4 + VALUE_SIZE).ok_or(result::INVALID_ADDRESS)?;
    p.motors(request.u32(0)).set(request.u32(0), bytes);
    Ok(())
}

/// `SendVibrationValues`: a list of handles, and one of values.
pub(super) fn send_all(p: &mut Process, request: &Request) -> Result<(), u32> {
    /// More than any program has controllers for.
    const MOST: u64 = 64;
    let ((handles, size), (values, values_size)) = (request.input(0), request.input(1));
    let count = (size / 4).min(values_size / VALUE_SIZE as u64).min(MOST) as usize;
    let mut handle_bytes = vec![0; count * 4];
    let mut value_bytes = vec![0; count * VALUE_SIZE];
    p.mem.read_bytes(handles, &mut handle_bytes).map_err(|_| result::INVALID_ADDRESS)?;
    p.mem.read_bytes(values, &mut value_bytes).map_err(|_| result::INVALID_ADDRESS)?;
    for (handle, value) in handle_bytes.chunks_exact(4).zip(value_bytes.chunks_exact(VALUE_SIZE)) {
        let handle = u32::from_le_bytes([handle[0], handle[1], handle[2], handle[3]]);
        p.motors(handle).set(handle, value);
    }
    Ok(())
}

/// `GetActualVibrationValue`.
pub(super) fn actual(p: &mut Process, request: &Request, reply: &mut Reply) {
    for v in p.motors(request.u32(0)).0[side(request.u32(0))].0 {
        reply.u32(v.to_bits());
    }
}

impl Process {
    /// How the controller shakes now.
    pub fn vibration(&self) -> Vibration {
        self.system.motors.felt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stronger_side_is_felt() {
        let mut motors = Motors::default();
        assert_eq!(motors.felt(), Vibration::default());
        let bytes = |v: [f32; 4]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        motors.set(0x0000_0000, &bytes([0.5, 160.0, 0.1, 320.0]));
        motors.set(0x0001_0000, &bytes([0.2, 160.0, 7.0, 320.0]));
        assert_eq!(motors.felt(), Vibration { low: 0.5, high: 1.0 });
        motors.set(0, &bytes([f32::NAN, 0.0, 0.0, 0.0]));
        motors.set(0x0001_0000, &bytes([0.0, 160.0, 0.0, 320.0]));
        assert_eq!(motors.felt(), Vibration::default());
    }
}
