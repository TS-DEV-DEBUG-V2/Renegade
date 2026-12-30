// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/sensors.rs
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

//! Gamepads with a gyroscope and an accelerometer. Systems do not hand these on, so they are read from the gamepads
//! themselves: DualShock 4 and DualSense, connected with a cable.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};
use renegadekernel::Motion;

const SONY: u16 = 0x054c;
const DUALSHOCK_4: [u16; 2] = [0x05c4, 0x09cc];
const DUALSENSE: [u16; 2] = [0x0ce6, 0x0df2];
/// What comes over a cable, which has the sensors in it without being asked.
const REPORT: u8 = 1;
const REPORT_SIZE: usize = 64;

/// Acceleration in multiples of gravity, and turns in a second, along the console's axes.
type Sample = ([f32; 3], [f32; 3]);

#[derive(Default)]
struct Shared {
    sum: Sample,
    count: u32,
    last: Option<(Sample, Instant)>,
    is_reading: bool,
}

#[derive(Clone, Default)]
pub struct Sensors(Arc<Mutex<Shared>>);

/// Reads a report whose sensors start at `at`.
fn sample(report: &[u8], at: usize) -> Option<Sample> {
    /// Steps for a turn of one degree in a second, and for the pull of the earth.
    const DEGREE: f32 = 16.4;
    const GRAVITY: f32 = 8192.0;
    let bytes = report.get(at..at + 12)?;
    let v: [f32; 6] = std::array::from_fn(|i| i16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]) as f32);
    let [pitch, yaw, roll] = [v[0], v[1], v[2]].map(|s| s / DEGREE / 360.0);
    let [x, y, z] = [v[3], v[4], v[5]].map(|a| a / GRAVITY);
    // Up is their Y and the console's Z, and towards the player is their Z. They also show the push of the table where the
    // console shows the pull of the earth.
    Some(([-x, z, -y], [pitch, -roll, yaw]))
}

/// Gyroscopes turn a little even while they lie still. This finds out how much.
#[derive(Default)]
struct Drift {
    is: [f32; 3],
    before: [f32; 3],
    still: u32,
}

impl Drift {
    fn remove(&mut self, speed: [f32; 3]) -> [f32; 3] {
        const SLOW: f32 = 0.03;
        const STEADY: f32 = 0.004;
        /// Reports in about half a second.
        const LONG: u32 = 125;
        let is_still = (0..3).all(|i| speed[i].abs() < SLOW && (speed[i] - self.before[i]).abs() < STEADY);
        self.before = speed;
        self.still = if is_still { self.still.saturating_add(1) } else { 0 };
        if self.still > LONG {
            self.is = std::array::from_fn(|i| self.is[i] + (speed[i] - self.is[i]) * 0.02);
        }
        std::array::from_fn(|i| speed[i] - self.is[i])
    }
}

impl Sensors {
    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, new: Sample) {
        let shared = &mut *self.lock();
        for (sum, new) in [(&mut shared.sum.0, new.0), (&mut shared.sum.1, new.1)] {
            *sum = std::array::from_fn(|i| sum[i] + new[i]);
        }
        shared.count += 1;
        shared.last = Some((new, Instant::now()));
    }

    /// What was measured since the last time. `None` without such a gamepad.
    pub fn take(&self) -> Option<Motion> {
        const FRESH: Duration = Duration::from_millis(200);
        let shared = &mut *self.lock();
        let (last, _) = shared.last.filter(|(_, when)| when.elapsed() < FRESH)?;
        let (sum, count) = (std::mem::take(&mut shared.sum), std::mem::take(&mut shared.count));
        let mean = |v: [f32; 3]| v.map(|v| v / count as f32);
        let (acceleration, speed) = if count == 0 { last } else { (mean(sum.0), mean(sum.1)) };
        Some(Motion::Sensors { acceleration, speed })
    }

    /// A gamepad was connected. Listens to it if it is one of those.
    pub fn look(&self, vendor: Option<u16>) {
        if vendor.is_some_and(|v| v != SONY) || std::mem::replace(&mut self.lock().is_reading, true) {
            return;
        }
        let sensors = self.clone();
        let started = std::thread::Builder::new().name("sensors".into()).spawn(move || {
            if let Err(error) = sensors.read() {
                renegadelog::debug!(Input, "The gamepad's sensors are not read: {error}");
            }
            sensors.lock().is_reading = false;
        });
        if started.is_err() {
            self.lock().is_reading = false;
        }
    }

    /// Reads until the gamepad is gone.
    fn read(&self) -> Result<(), hidapi::HidError> {
        /// Of the page and the use that gamepads have.
        const GAMEPAD: (u16, u16) = (1, 5);
        const PATIENCE: i32 = 1000;
        let api = HidApi::new()?;
        let known = api.device_list().filter(|d| d.vendor_id() == SONY && (d.usage_page(), d.usage()) == GAMEPAD).find_map(|d| {
            let at = if DUALSHOCK_4.contains(&d.product_id()) {
                13
            } else if DUALSENSE.contains(&d.product_id()) {
                16
            } else {
                return None;
            };
            Some((d, at))
        });
        let Some((info, at)) = known else { return Ok(()) };
        let device: HidDevice = info.open_device(&api)?;
        let (mut report, mut drift, mut told) = ([0; REPORT_SIZE], Drift::default(), false);
        loop {
            let size = device.read_timeout(&mut report, PATIENCE)?;
            // Without a cable the reports are shorter.
            if size < REPORT_SIZE || report[0] != REPORT {
                continue;
            }
            if let Some((acceleration, speed)) = sample(&report, at) {
                if !std::mem::replace(&mut told, true) {
                    renegadelog::info!(Input, "The gamepad has motion sensors");
                }
                self.add((acceleration, drift.remove(speed)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axes_are_those_of_the_console() {
        let mut report = [0; REPORT_SIZE];
        // On a table, turned to the left at 90 degrees a second.
        report[18..20].copy_from_slice(&1476i16.to_le_bytes());
        report[24..26].copy_from_slice(&8192i16.to_le_bytes());
        let (acceleration, speed) = sample(&report, 16).unwrap();
        assert_eq!((acceleration[2], speed[2]), (-1.0, 0.25));
        assert!(sample(&report[..20], 16).is_none());
    }

    #[test]
    fn samples_are_averaged_and_get_old() {
        let sensors = Sensors::default();
        assert!(sensors.take().is_none());
        sensors.add(([0.0; 3], [1.0, 0.0, 0.0]));
        sensors.add(([0.0; 3], [2.0, 0.0, 0.0]));
        let speed = |motion| match motion {
            Some(Motion::Sensors { speed, .. }) => Some(speed[0]),
            _ => None,
        };
        // Then the last one stays for a while.
        assert_eq!((speed(sensors.take()), speed(sensors.take())), (Some(1.5), Some(2.0)));
    }

    #[test]
    fn drift_goes_away_and_turning_stays() {
        let mut drift = Drift::default();
        let still = (0..1000).map(|_| drift.remove([0.01, 0.0, -0.005])).last().unwrap();
        assert!(still.iter().all(|s| s.abs() < 0.0005), "{still:?}");
        let turning = (0..100).map(|i| drift.remove([0.2 + i as f32 * 0.01, 0.0, 0.0])).last().unwrap();
        assert!(turning[0] > 1.1);
    }
}
