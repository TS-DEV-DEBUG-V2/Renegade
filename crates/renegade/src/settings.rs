// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/settings.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! What the user chose, and how much was played.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use renegadekernel::NetworkAccess;
use renegadelog::Level;
use serde::{Deserialize, Serialize};

use crate::accounts::Accounts;
use crate::data;
use crate::input::Bindings;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Network {
    Off,
    Local,
    Open,
}

impl Network {
    pub fn access(self) -> NetworkAccess {
        match self {
            Network::Off => NetworkAccess::Off,
            Network::Local => NetworkAccess::Local,
            Network::Open => NetworkAccess::Open,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Detail {
    Quiet,
    Normal,
    All,
}

impl Detail {
    pub fn level(self) -> Level {
        match self {
            Detail::Quiet => Level::Warning,
            Detail::Normal => Level::Info,
            Detail::All => Level::Debug,
        }
    }
}

/// How pictures are made between those of the program.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Smoothing {
    #[default]
    Off,
    Mix,
    Motion,
    Fine,
}

impl Smoothing {
    pub fn method(self) -> renegaderender::Method {
        use renegaderender::Method;
        match self {
            Smoothing::Off => Method::Off,
            Smoothing::Mix => Method::Mix,
            Smoothing::Motion => Method::Motion,
            Smoothing::Fine => Method::Fine,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub folders: Vec<PathBuf>,
    pub volume: u32,
    /// How many pixels there are in each direction, in percent of what programs ask for.
    pub resolution: u32,
    /// Whether pictures are made between those of the program, and how many are shown for each one.
    pub smoothing: Smoothing,
    pub times: u32,
    pub fullscreen: bool,
    pub network: Network,
    pub log: Detail,
    pub shows_speed: bool,
    /// Whether the left mouse button is a finger on the touchscreen.
    pub mouse_touches: bool,
    /// How strongly gamepads vibrate, in percent.
    pub rumble: u32,
    pub animations: bool,
    pub bindings: Bindings,
    pub accounts: Accounts,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            folders: Vec::new(),
            volume: 100,
            resolution: 100,
            smoothing: Smoothing::Off,
            times: 2,
            fullscreen: false,
            network: Network::Off,
            log: Detail::Normal,
            shows_speed: false,
            mouse_touches: true,
            rumble: 100,
            animations: true,
            bindings: Bindings::default(),
            accounts: Accounts::default(),
        }
    }
}

/// How much a program was used.
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Played {
    pub seconds: u64,
    /// Seconds since 1970.
    pub last: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub settings: Settings,
    pub played: HashMap<PathBuf, Played>,
    /// The settings without and with what was given on the command line, which only counts this time.
    #[serde(skip)]
    given: Option<(Settings, Settings)>,
}

impl Saved {
    /// What was saved last. The first time, folders with games next to Renegade are already chosen.
    pub fn load() -> Saved {
        let text = match fs::read(data::settings()) {
            Ok(text) => text,
            Err(_) => {
                let folders = ["games", "homebrew"].map(|name| data::program().join(name));
                let folders = folders.into_iter().filter(|f| f.is_dir()).collect();
                return Saved { settings: Settings { folders, ..Settings::default() }, ..Saved::default() };
            }
        };
        let mut saved = serde_json::from_slice(&text).unwrap_or_else(|error| {
            // Kept, so that nothing is lost when the new ones are written.
            let _ = fs::rename(data::settings(), data::settings().with_extension("broken.json"));
            renegadelog::error!(App, "The settings are broken, so they start anew: {error}");
            Saved::default()
        });
        saved.settings.bindings.complete();
        saved
    }

    /// Changes settings for this time only, unless they are changed again.
    pub fn give(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.settings.clone();
        change(&mut self.settings);
        self.given = Some((before, self.settings.clone()));
    }

    fn lasting(&self) -> Settings {
        let mut now = self.settings.clone();
        if let Some((before, given)) = &self.given {
            now.resolution = if now.resolution == given.resolution { before.resolution } else { now.resolution };
            now.volume = if now.volume == given.volume { before.volume } else { now.volume };
            now.network = if now.network == given.network { before.network } else { now.network };
            now.log = if now.log == given.log { before.log } else { now.log };
            now.fullscreen = if now.fullscreen == given.fullscreen { before.fullscreen } else { now.fullscreen };
        }
        now
    }

    pub fn save(&self) {
        let lasting = Saved { settings: self.lasting(), played: self.played.clone(), given: None };
        let write = || {
            fs::create_dir_all(data::folder())?;
            // First to another file, so that the old one survives if this goes wrong.
            let new = data::settings().with_extension("new");
            fs::write(&new, serde_json::to_vec_pretty(&lasting)?)?;
            fs::rename(new, data::settings())
        };
        if let Err(error) = write() {
            renegadelog::error!(App, "The settings cannot be saved: {error}");
        }
    }

    pub fn add_time(&mut self, path: PathBuf, time: Duration) {
        let played = self.played.entry(path).or_default();
        played.seconds += time.as_secs();
        played.last = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_given_does_not_last() {
        let mut saved = Saved::default();
        saved.give(|s| (s.volume, s.log) = (10, Detail::All));
        saved.settings.log = Detail::Quiet;
        assert_eq!((saved.lasting().volume, saved.lasting().log), (100, Detail::Quiet));
    }

    #[test]
    fn settings_of_the_first_launcher_still_load() {
        let old = r#"{"settings":{"folders":["games"],"volume":40,"fullscreen":true,"network":"off","log":"all"},
            "played":{"a":{"seconds":13,"last":5}}}"#;
        let saved: Saved = serde_json::from_str(old).unwrap();
        assert_eq!((saved.settings.volume, saved.settings.log, saved.settings.fullscreen), (40, Detail::All, true));
        assert_eq!(saved.settings.bindings, Bindings::default());
        assert_eq!(saved.played[&PathBuf::from("a")].seconds, 13);
    }
}
