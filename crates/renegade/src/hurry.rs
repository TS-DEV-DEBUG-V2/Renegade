// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/hurry.rs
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

//! Lets time go at another speed without a window, where nobody can hold a key. This shows how much faster than needed a game
//! could run, as most of them never draw more pictures than they want.

use std::time::Duration;

/// Percent, and from when on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hurry {
    percent: u32,
    from: Duration,
}

impl Hurry {
    /// Reads something like `200` or `200@30`.
    pub fn read(text: &str) -> Option<Hurry> {
        let (percent, from) = text.split_once('@').unwrap_or((text, "0"));
        let from = Duration::try_from_secs_f64(from.parse().ok()?).ok()?;
        let percent = percent.parse().ok().filter(|p| (10..=1000).contains(p))?;
        Some(Hurry { percent, from })
    }

    /// Does it when the time comes.
    pub fn start(self) {
        std::thread::spawn(move || {
            std::thread::sleep(self.from);
            renegadelog::info!(Speed, "Time goes at {} % from now on", self.percent);
            renegadekernel::set_speed(self.percent);
        });
    }
}

#[test]
fn speeds_are_read() {
    let hurry = |percent, from| Some(Hurry { percent, from: Duration::from_secs_f32(from) });
    assert_eq!((Hurry::read("200"), Hurry::read("50@1.5")), (hurry(200, 0.0), hurry(50, 1.5)));
    assert_eq!([Hurry::read(""), Hurry::read("5"), Hurry::read("200@"), Hurry::read("200@-1")], [None; 4]);
}
