// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/graphics.rs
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

//! The settings for graphics that are only on the big settings page: what draws, how many pixels there are, and how they
//! get to the screen.

use std::sync::{Mutex, OnceLock};

use egui::Ui;
use renegaderender::{Api, Filter};

use crate::settings::{NewShaders, Settings};
use crate::ui::rows;

/// In percent of the pixels that programs ask for in each direction. Those below 100 are the steps of AMD's Super
/// Resolution.
const RESOLUTIONS: [(u32, &str); 12] = [
    (33, "33 %"),
    (50, "50 %"),
    (59, "59 %"),
    (67, "67 %"),
    (77, "77 %"),
    (100, "100 %"),
    (125, "125 %"),
    (150, "150 %"),
    (200, "200 %"),
    (300, "300 %"),
    (400, "400 %"),
    (600, "600 %"),
];

const FILTERS: [(Filter, &str); 4] =
    [(Filter::Smooth, "Smooth"), (Filter::Sharp, "Sharp"), (Filter::Fsr, "AMD FSR"), (Filter::Pixels, "Pixels")];

const ANISOTROPY: [(u32, &str); 6] = [(0, "As the game"), (1, "Off"), (2, "2x"), (4, "4x"), (8, "8x"), (16, "16x")];

/// What this computer has. Asking drivers can take a moment, and the page must not stand still for that.
fn hosts() -> Option<&'static [(Api, Vec<String>)]> {
    static KNOWN: OnceLock<&'static [(Api, Vec<String>)]> = OnceLock::new();
    static IS_ASKED: Mutex<bool> = Mutex::new(false);
    let mut is_asked = IS_ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if !std::mem::replace(&mut *is_asked, true) {
        let ask = || {
            let _ = KNOWN.set(renegaderender::available());
        };
        let _ = std::thread::Builder::new().name("graphics cards".into()).spawn(ask);
    }
    KNOWN.get().copied()
}

/// What a resolution is called in the settings of games.
fn quality(percent: u32) -> &'static str {
    match percent {
        0..=49 => "Ultra performance. For the slowest computers.",
        50..=58 => "Performance. A quarter of the pixels.",
        59..=66 => "Balanced.",
        67..=76 => "Quality. Less than half of the pixels.",
        77..=99 => "Ultra quality.",
        100 => "As many pixels as on the console.",
        _ => "More pixels than on the console, for a sharper picture. Needs a faster graphics card.",
    }
}

pub fn show(ui: &mut Ui, settings: &mut Settings) -> bool {
    let mut changed = false;
    let all = hosts();
    let mut apis = vec![(Api::Auto, Api::Auto.name())];
    apis.extend(all.into_iter().flatten().map(|(api, _)| (*api, api.name())));
    if !apis.iter().any(|a| a.0 == settings.api) {
        apis.push((settings.api, settings.api.name()));
    }
    let note = match settings.api {
        Api::Dx12 => "Large games may miss things here, so Vulkan is better if it works. Counts from the next start.",
        _ => "What WebGPU uses to reach the graphics card. Counts from the next start of Renegade.",
    };
    if rows::choice(ui, "WebGPU renderer", note, &mut settings.api, &apis) {
        // The names are not the same everywhere.
        (settings.card, changed) = (None, true);
    }
    let mut cards: Vec<&str> = Vec::new();
    for (_, names) in all.into_iter().flatten().filter(|a| settings.api == Api::Auto || a.0 == settings.api) {
        names.iter().filter(|n| !cards.contains(&n.as_str())).map(|n| n.as_str()).collect::<Vec<_>>().into_iter().for_each(|n| cards.push(n));
    }
    if cards.len() > 1 {
        let mut now = settings.card.as_ref().and_then(|c| cards.iter().position(|n| n == c)).map_or(0, |i| i + 1);
        let names: Vec<(usize, &str)> = std::iter::once((0, "The fastest")).chain(cards.iter().enumerate().map(|(i, n)| (i + 1, *n))).collect();
        let note = format!("Now: {}. Counts from the next start of Renegade.", names[now].1);
        if rows::choice(ui, "Graphics card", &note, &mut now, &names) {
            (settings.card, changed) = ((now != 0).then(|| cards[now - 1].to_string()), true);
        }
    }
    changed | picture(ui, settings)
}

/// What can be different for each game.
pub fn picture(ui: &mut Ui, settings: &mut Settings) -> bool {
    let mut changed = rows::choice(ui, "3D resolution", quality(settings.resolution), &mut settings.resolution, &RESOLUTIONS);
    let note = match settings.filter {
        Filter::Smooth => "How the picture is made as large as the window. This one is a little soft.",
        Filter::Sharp => "Finds edges and keeps them sharp in windows that are larger than the picture.",
        Filter::Fsr => "AMD FidelityFX Super Resolution. Best with a 3D resolution of 50 to 77 %.",
        Filter::Pixels => "Every pixel stays a square. For games that are made of pixels.",
    };
    changed |= rows::choice(ui, "Upscaling", note, &mut settings.filter, &FILTERS);
    if settings.filter == Filter::Fsr {
        let note = "How much FSR sharpens. At 0 % it only makes the picture larger.";
        changed |= rows::slider(ui, "Sharpness", note, &mut settings.sharpness, 100);
    }
    let note = "Keeps the ground sharp far away. Costs almost nothing on most graphics cards.";
    changed |= rows::choice(ui, "Texture sharpness", note, &mut settings.anisotropy, &ANISOTROPY);
    changed |= rows::slider(ui, "Brightness", "", &mut settings.brightness, 200);
    changed |= rows::slider(ui, "Contrast", "", &mut settings.contrast, 200);
    changed |= rows::slider(ui, "Saturation", "How strong colors are.", &mut settings.saturation, 200);
    let note = match settings.new_shaders {
        NewShaders::Wait => "The game stops for a moment whenever it shows something for the first time. Nothing is ever missing.",
        NewShaders::Smart => "New things appear a moment later, and the game keeps going. It only waits for what is drawn once.",
        NewShaders::Skip => "It never waits. Some things may never appear.",
    };
    let all = [(NewShaders::Wait, "Wait"), (NewShaders::Smart, "Smart"), (NewShaders::Skip, "Never wait")];
    changed |= rows::choice(ui, "New shaders", note, &mut settings.new_shaders, &all);
    let note = "Without it pictures show sooner, but can be torn.";
    changed |= rows::switch(ui, "Vertical sync", note, &mut settings.vsync);
    let note = "Covers black bars. Everything looks wider or higher than it should.";
    changed |= rows::switch(ui, "Fill the window", note, &mut settings.fills);
    changed
}

#[test]
fn every_resolution_has_a_name() {
    assert!(RESOLUTIONS.windows(2).all(|r| r[0].0 < r[1].0));
    assert_eq!(quality(67), "Quality. Less than half of the pixels.");
}
