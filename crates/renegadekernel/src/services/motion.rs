// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/motion.rs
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

//! How the console is held and moved, which programs read as an accelerometer, a gyroscope and a posture.
//!
//! Lying flat, X goes to the right, Y away from the player along the screen, and Z up out of it.

use std::f32::consts::TAU;

use crate::Process;

/// What the frontend knows about how the player moves the controller.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Motion {
    /// Someone without sensors wants the console turned like this, in whole turns: up and down around X, to the sides
    /// around Y, and flat around Z. It gets there quickly, but as a hand would.
    Posture { turns: [f32; 3], is_shaken: bool },
    /// From real sensors: acceleration in multiples of gravity, and turns in a second.
    Sensors { acceleration: [f32; 3], speed: [f32; 3] },
}

impl Default for Motion {
    fn default() -> Motion {
        Motion::Posture { turns: [0.0; 3], is_shaken: false }
    }
}

type Matrix = [[f32; 3]; 3];
const FLAT: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
/// What an accelerometer shows for a console that lies on a table.
const REST: [f32; 3] = [0.0, 0.0, -1.0];

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|i| a[r][i] * b[i][c]).sum()))
}

fn turned(m: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| m[c][r]))
}

fn apply(m: &Matrix, v: [f32; 3]) -> [f32; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn length(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A turn around a vector, by as many radians as it is long.
fn rotation(v: [f32; 3]) -> Matrix {
    let angle = length(v);
    if angle < 1e-7 {
        return FLAT;
    }
    let ([x, y, z], (s, c)) = (v.map(|a| a / angle), angle.sin_cos());
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

/// Small mistakes add up, so the axes have to be made straight again.
fn straight(m: &Matrix) -> Matrix {
    let unit = |v: [f32; 3]| {
        let size = length(v).max(1e-6);
        v.map(|x| x / size)
    };
    let columns = turned(m);
    let x = unit(columns[0]);
    let along: f32 = (0..3).map(|i| x[i] * columns[1][i]).sum();
    let y = unit(std::array::from_fn(|i| columns[1][i] - along * x[i]));
    turned(&[x, y, cross(x, y)])
}

/// Follows the movement from one report to the next.
pub struct Attitude {
    /// From the axes of the console to those of the room.
    matrix: Matrix,
    turns: [f32; 3],
    /// All turning since the start.
    total: [f32; 3],
    shaken: f32,
    had_sensors: bool,
    is_still: bool,
}

impl Default for Attitude {
    fn default() -> Attitude {
        Attitude { matrix: FLAT, turns: [0.0; 3], total: [0.0; 3], shaken: 0.0, had_sensors: false, is_still: true }
    }
}

struct Report {
    acceleration: [f32; 3],
    speed: [f32; 3],
    total: [f32; 3],
    /// The axes of the console, as seen from the room.
    axes: Matrix,
}

impl Attitude {
    fn step(&mut self, motion: Motion, seconds: f32) -> Report {
        let (acceleration, speed) = match motion {
            Motion::Posture { turns, is_shaken } => self.follow(turns, is_shaken, seconds),
            Motion::Sensors { acceleration, speed } => {
                self.had_sensors = true;
                self.sense(acceleration, speed, seconds);
                (acceleration, speed)
            }
        };
        self.total = std::array::from_fn(|i| self.total[i] + speed[i] * seconds);
        // Shaking stops for a moment at each end.
        let is_shaken = matches!(motion, Motion::Posture { is_shaken: true, .. });
        self.is_still = !is_shaken && length(speed) < 0.01 && (length(acceleration) - 1.0).abs() < 0.05;
        Report { acceleration, speed, total: self.total, axes: turned(&self.matrix) }
    }

    fn follow(&mut self, wanted: [f32; 3], is_shaken: bool, seconds: f32) -> ([f32; 3], [f32; 3]) {
        /// How quickly hands follow, and how often they shake.
        const QUICK: f32 = 14.0;
        const SHAKES: f32 = 6.0;
        const STRENGTH: f32 = 3.5;
        let part = 1.0 - (-QUICK * seconds).exp();
        self.turns = std::array::from_fn(|i| {
            let left = wanted[i] - self.turns[i];
            if left.abs() < 1e-4 { wanted[i] } else { self.turns[i] + left * part }
        });
        let [x, y, z] = self.turns.map(|t| t * TAU);
        let new = product(&product(&rotation([0.0, 0.0, z]), &rotation([x, 0.0, 0.0])), &rotation([0.0, y, 0.0]));
        let change = product(&turned(&self.matrix), &new);
        // Sensors may have left it anywhere.
        let was_elsewhere = std::mem::take(&mut self.had_sensors);
        let around = [change[2][1] - change[1][2], change[0][2] - change[2][0], change[1][0] - change[0][1]];
        let speed = if was_elsewhere { [0.0; 3] } else { around.map(|a| a / 2.0 / seconds / TAU) };
        self.matrix = new;
        let mut acceleration = apply(&turned(&new), REST);
        self.shaken = if is_shaken { self.shaken + seconds } else { 0.0 };
        if is_shaken {
            let push = (self.shaken * SHAKES * TAU).sin() * STRENGTH;
            acceleration[0] += push;
            acceleration[2] += push;
        }
        (acceleration, speed)
    }

    fn sense(&mut self, acceleration: [f32; 3], speed: [f32; 3], seconds: f32) {
        self.matrix = straight(&product(&self.matrix, &rotation(speed.map(|s| s * seconds * TAU))));
        // While nothing else pulls, the accelerometer knows where down is, and the gyroscope only drifts away from it.
        const TRUST: f32 = 0.02;
        let size = length(acceleration);
        if (0.9..1.1).contains(&size) {
            let down = apply(&self.matrix, acceleration.map(|a| a / size));
            let correction = cross(down, REST).map(|c| c * TRUST);
            self.matrix = straight(&product(&rotation(correction), &self.matrix));
        }
    }
}

impl Process {
    pub(crate) fn is_still(&self) -> bool {
        self.system.attitude.is_still
    }

    /// Reports the movement of the handheld console at `state`, where its history starts.
    pub(super) fn update_motion(&mut self, state: usize, sample: u64) {
        const ENTRIES: u64 = 17;
        const ENTRY_SIZE: usize = 0x68;
        /// Between two pictures.
        const SECONDS: f32 = 1.0 / 60.0;
        const CONNECTED: u32 = 1;
        let motion = self.system.controller.motion;
        let report = self.system.attitude.step(motion, SECONDS);
        let Some(shared) = self.system.hid.map(|i| &self.shared[i]) else { return };
        let mut entry = Vec::with_capacity(ENTRY_SIZE);
        for v in [sample, (SECONDS * 1e9) as u64, sample] {
            entry.extend_from_slice(&v.to_le_bytes());
        }
        let vectors = [report.acceleration, report.speed, report.total, report.axes[0], report.axes[1], report.axes[2]];
        for v in vectors.iter().flatten() {
            entry.extend_from_slice(&v.to_le_bytes());
        }
        entry.extend_from_slice(&CONNECTED.to_le_bytes());
        entry.resize(ENTRY_SIZE, 0);
        let slot = sample % ENTRIES;
        shared.write(state + 0x20 + slot as usize * ENTRY_SIZE, &entry);
        for (i, v) in [0, ENTRIES, slot, sample.min(ENTRIES - 1)].into_iter().enumerate() {
            shared.write(state + i * 8, &v.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 1.0 / 60.0;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02)
    }

    #[test]
    fn a_table_is_still() {
        let mut attitude = Attitude::default();
        let report = attitude.step(Motion::default(), STEP);
        assert!(near(report.acceleration, REST) && near(report.speed, [0.0; 3]) && attitude.is_still);
        assert_eq!(report.axes, FLAT);
    }

    #[test]
    fn a_posture_is_reached_by_turning() {
        for axis in 0..3 {
            let mut attitude = Attitude::default();
            let mut turns = [0.0; 3];
            turns[axis] = 0.25;
            let reports: Vec<_> = (0..90).map(|_| attitude.step(Motion::Posture { turns, is_shaken: false }, STEP)).collect();
            assert!(!reports[0].speed.iter().all(|s| s.abs() < 0.1));
            // The gyroscope agrees with where it ends.
            assert!((reports[89].total[axis] - 0.25).abs() < 0.02, "{axis}: {:?}", reports[89].total);
            // Tilted up, gravity pulls towards the player, and tilted to the right, to the right.
            let right = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], REST][axis];
            assert!(near(reports[89].acceleration, right), "{axis}: {:?}", reports[89].acceleration);
            assert!(attitude.is_still);
        }
    }

    #[test]
    fn sensors_say_the_same_as_the_posture_they_come_from() {
        let (mut hand, mut sensors) = (Attitude::default(), Attitude::default());
        let motion = Motion::Posture { turns: [0.1, -0.15, 0.2], is_shaken: false };
        for _ in 0..90 {
            let made = hand.step(motion, STEP);
            let seen = sensors.step(Motion::Sensors { acceleration: made.acceleration, speed: made.speed }, STEP);
            for (a, b) in made.axes.iter().zip(seen.axes) {
                assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.08), "{:?} {:?}", made.axes, seen.axes);
            }
        }
        // Going back to the hand is not a sudden turn.
        let report = sensors.step(Motion::default(), STEP);
        assert_eq!(report.speed, [0.0; 3]);
    }

    #[test]
    fn shaking_is_strong() {
        let mut attitude = Attitude::default();
        let shake = Motion::Posture { turns: [0.0; 3], is_shaken: true };
        let most = (0..60).map(|_| length(attitude.step(shake, STEP).acceleration)).fold(0.0, f32::max);
        assert!(most > 3.0 && !attitude.is_still, "{most}");
    }
}
