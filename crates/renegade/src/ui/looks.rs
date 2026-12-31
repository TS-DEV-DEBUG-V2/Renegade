// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/looks.rs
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

//! Settings for how smooth programs look. They count at once, also while something runs.

use egui::Ui;

use crate::lossless;
use crate::settings::{Behind, Settings, Smoothing};
use crate::ui::rows;

const METHODS: [(Smoothing, &str); 6] = [
    (Smoothing::Off, "Off"),
    (Smoothing::Mix, "Mix"),
    (Smoothing::Motion, "Motion"),
    (Smoothing::Fine, "Fine motion"),
    (Smoothing::Rife, "AI (RIFE)"),
    (Smoothing::Lossless, "Lossless"),
];

const BEHIND: [(Behind, &str); 3] = [(Behind::Slow, "Slow down"), (Behind::Auto, "Automatic"), (Behind::Lag, "Lag")];

const TIMES: [(u32, &str); 6] = [(2, "x2"), (3, "x3"), (4, "x4"), (5, "x5"), (6, "x6"), (8, "x8")];

pub fn show(ui: &mut Ui, settings: &mut Settings) -> bool {
    let note = match settings.behind {
        Behind::Slow => "Every picture is shown, and the game itself gets slower.",
        Behind::Auto => "Pictures are left out where that keeps the game at its speed.",
        Behind::Lag => "Pictures are left out in all games, so that they keep their speed.",
    };
    let mut changed = rows::choice(ui, "When a game is too slow", note, &mut settings.behind, &BEHIND);
    let note = match settings.smoothing {
        Smoothing::Off => "Makes pictures between those of the game, for smoother motion.",
        Smoothing::Mix => "Mixes two pictures. Needs almost nothing, but motion looks soft.",
        Smoothing::Motion => "Follows what moves. A good choice for most games.",
        Smoothing::Fine => "Follows smaller things too, and needs a faster GPU.",
        Smoothing::Rife => "A neural network makes the pictures. Made for hard motion, and needs a fast GPU.",
        Smoothing::Lossless => "The shaders of your own Lossless.dll make them. Fast, and good with motion.",
    };
    changed |= rows::choice(ui, "Frame generation", note, &mut settings.smoothing, &METHODS);
    if settings.smoothing == Smoothing::Lossless {
        if let Some(file) = lossless::chosen() {
            settings.lossless = Some(file);
            changed = true;
        }
        let note = lossless::note(settings.lossless.as_deref());
        if rows::action(ui, "Lossless.dll", &note, "Choose") {
            lossless::choose(ui.ctx());
        }
    }
    if settings.smoothing != Smoothing::Off {
        let note = "As many pictures for each one of the game, up to what your screen can show. Buttons react a little later.";
        changed |= rows::choice(ui, "Pictures", note, &mut settings.times, &TIMES);
    }
    changed
}
