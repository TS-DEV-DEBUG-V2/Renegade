// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/rumble.rs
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

//! Shaking the gamepad when a game wants it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat};
use gilrs::{GamepadId, Gilrs};
use renegadekernel::Vibration;

/// In percent, for all games.
pub static STRENGTH: AtomicU32 = AtomicU32::new(100);

#[derive(Default)]
struct Motors {
    /// The heavy motor and the light one, if the gamepad has them.
    effects: Option<[Effect; 2]>,
    /// What they do now.
    now: [f32; 2],
}

/// The motors of the gamepad that is used. Can be told what to do from anywhere.
#[derive(Clone, Default)]
pub struct Rumble(Arc<Mutex<Motors>>);

/// Motors do nothing at all when they get too little.
fn gain(strength: f32, percent: u32) -> f32 {
    const LEAST: f32 = 0.01;
    let strength = strength * percent.min(100) as f32 / 100.0;
    if strength < LEAST { 0.0 } else { strength.min(1.0).powf(0.75) }
}

impl Rumble {
    fn motors(&self) -> MutexGuard<'_, Motors> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Uses the motors of this gamepad from now on. Only the thread that listens to gamepads can do this.
    pub fn attach(&self, gilrs: &mut Gilrs, pad: Option<GamepadId>) {
        let can = |id: &GamepadId| gilrs.connected_gamepad(*id).is_some_and(|pad| pad.is_ff_supported());
        let effects = pad.filter(can).and_then(|id| {
            let kinds = [BaseEffectType::Strong { magnitude: u16::MAX }, BaseEffectType::Weak { magnitude: u16::MAX }];
            let make = |kind| {
                let effect = BaseEffect { kind, ..BaseEffect::default() };
                EffectBuilder::new().add_effect(effect).repeat(Repeat::Infinitely).gain(0.0).gamepads(&[id]).finish(gilrs)
            };
            match kinds.map(make) {
                [Ok(heavy), Ok(light)] => Some([heavy, light]),
                [Err(error), _] | [_, Err(error)] => {
                    renegadelog::warn!(Input, "This gamepad cannot vibrate: {error}");
                    None
                }
            }
        });
        *self.motors() = Motors { effects, now: [0.0; 2] };
    }

    /// Has to be called whenever it changes, and may be called more often.
    pub fn set(&self, wanted: Vibration) {
        let percent = STRENGTH.load(Ordering::Relaxed);
        self.apply([wanted.low, wanted.high].map(|strength| gain(strength, percent)));
    }

    fn apply(&self, wanted: [f32; 2]) {
        let motors = &mut *self.motors();
        let Some(effects) = &motors.effects else { return };
        for ((effect, now), wanted) in effects.iter().zip(&mut motors.now).zip(wanted) {
            if *now == wanted {
                continue;
            }
            // These only fail when the gamepad is gone, and then it does not matter.
            let _ = effect.set_gain(wanted);
            if wanted == 0.0 {
                let _ = effect.stop();
            } else if *now == 0.0 {
                let _ = effect.play();
            }
            *now = wanted;
        }
    }

    /// A short one, to feel how strong it is.
    pub fn try_out(&self) {
        self.shake([0.7, 0.7], Duration::from_millis(250));
    }

    /// Shakes with the heavy and the light motor for some time.
    pub fn shake(&self, [low, high]: [f32; 2], long: Duration) {
        let rumble = self.clone();
        std::thread::spawn(move || {
            rumble.set(Vibration { low, high });
            std::thread::sleep(long);
            rumble.set(Vibration::default());
        });
    }
}

/// Stops the motors however a game ends.
pub struct Quiet(pub Rumble);

impl Drop for Quiet {
    fn drop(&mut self) {
        self.0.set(Vibration::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strength_is_what_was_chosen() {
        assert_eq!((gain(1.0, 100), gain(1.0, 0), gain(0.0, 100), gain(5.0, 100)), (1.0, 0.0, 0.0, 1.0));
        assert!(gain(0.5, 50) < gain(0.5, 100));
    }

    #[test]
    fn nothing_happens_without_a_gamepad() {
        let quiet = Quiet(Rumble::default());
        quiet.0.set(Vibration { low: 1.0, high: 1.0 });
        assert_eq!(quiet.0.motors().now, [0.0; 2]);
    }
}
