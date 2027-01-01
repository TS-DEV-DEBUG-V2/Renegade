// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/own.rs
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

//! Settings that only count for one game. They take the place of the usual ones while it runs.

use std::path::Path;

use serde_json::{Map, Value};

use crate::library;
use crate::settings::Settings;

/// Settings of one game, by their names in the file.
pub type Own = Map<String, Value>;

/// What a game can have for itself. The others belong to the user or to the computer.
const NAMES: [&str; 23] = [
    "resolution",
    "filter",
    "sharpness",
    "anisotropy",
    "newShaders",
    "vsync",
    "fills",
    "brightness",
    "contrast",
    "saturation",
    "smoothing",
    "times",
    "behind",
    "volume",
    "rumble",
    "fast",
    "language",
    "region",
    "docked",
    "hold",
    "showsSpeed",
    "showsShaders",
    "mouseTouches",
];

/// The name for a game: the number of its program, or the name of the file.
pub fn key(path: &Path) -> String {
    let name = || path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    library::id_of(path).map_or_else(name, |id| format!("{id:016x}"))
}

fn all(settings: &Settings) -> Own {
    match serde_json::to_value(settings) {
        Ok(Value::Object(map)) => map,
        _ => Own::new(),
    }
}

/// What a game would keep of these settings.
pub fn of(settings: &Settings) -> Own {
    let mut all = all(settings);
    all.retain(|name, _| NAMES.contains(&name.as_str()));
    all
}

/// The settings with those of a game in them. Values that make no sense any more are left out.
pub fn with(settings: &Settings, own: &Own) -> Settings {
    let mut now = settings.clone();
    for (name, value) in own.iter().filter(|o| NAMES.contains(&o.0.as_str())) {
        let mut changed = all(&now);
        changed.insert(name.clone(), value.clone());
        if let Ok(changed) = serde_json::from_value(Value::Object(changed)) {
            now = changed;
        }
    }
    now
}

#[test]
fn every_name_is_a_setting() {
    let all = of(&Settings::default());
    assert!(NAMES.iter().all(|name| all.contains_key(*name)), "{all:?}");
}

#[test]
fn games_have_their_own_settings() {
    let usual = Settings { resolution: 100, volume: 40, ..Settings::default() };
    let mut own = of(&Settings { resolution: 200, ..usual.clone() });
    own.insert("volume".into(), "loud".into());
    own.insert("folders".into(), Value::Array(vec!["elsewhere".into()]));
    let now = with(&usual, &own);
    assert_eq!((now.resolution, now.volume, now.folders.len()), (200, 40, 0));
}
