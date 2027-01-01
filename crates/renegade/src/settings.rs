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

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use renegadekernel::NetworkAccess;
use renegadelog::Level;
use serde::{Deserialize, Serialize};

use crate::accounts::Accounts;
use crate::figures::Figure;
use crate::data;
use crate::input::Bindings;
use crate::players::Hold;
use crate::own::{self, Own};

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
    Rife,
    /// With the DLL of another program, which the user has to have.
    Lossless,
}

impl Smoothing {
    pub fn method(self) -> renegaderender::Method {
        use renegaderender::Method;
        match self {
            Smoothing::Off => Method::Off,
            Smoothing::Mix => Method::Mix,
            Smoothing::Motion => Method::Motion,
            Smoothing::Fine => Method::Fine,
            Smoothing::Rife => Method::Rife,
            Smoothing::Lossless => Method::Lossless,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NewShaders {
    Wait,
    Smart,
    Skip,
}

impl NewShaders {
    fn choice(self) -> renegaderender::NewShaders {
        match self {
            NewShaders::Wait => renegaderender::NewShaders::Wait,
            NewShaders::Smart => renegaderender::NewShaders::Smart,
            NewShaders::Skip => renegaderender::NewShaders::Skip,
        }
    }
}

/// What happens to games that are too slow.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Behind {
    /// They slow down, and every picture is shown.
    Slow,
    #[default]
    Auto,
    /// They keep their speed, and pictures are left out.
    Lag,
}

impl Behind {
    pub fn slow(self) -> renegadekernel::Slow {
        use renegadekernel::Slow;
        match self {
            Behind::Slow => Slow::Down,
            Behind::Auto => Slow::Auto,
            Behind::Lag => Slow::Skip,
        }
    }

    pub fn named(name: &str) -> Option<Behind> {
        Some(match name {
            "slow" => Behind::Slow,
            "auto" => Behind::Auto,
            "lag" => Behind::Lag,
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub folders: Vec<PathBuf>,
    pub volume: u32,
    /// How many pixels there are in each direction, in percent of what programs ask for.
    pub resolution: u32,
    /// How the picture is made as large as the window.
    #[serde(with = "crate::filters")]
    pub filter: renegaderender::Filter,
    /// How much AMD's way sharpens, in percent.
    pub sharpness: u32,
    /// What WebGPU runs on, and the name of the graphics card. Nothing means the best one.
    #[serde(with = "crate::apis")]
    pub api: renegaderender::Api,
    pub card: Option<String>,
    /// How many samples textures get at an angle, or 0 for what programs want.
    pub anisotropy: u32,
    /// What happens to things whose shaders are still being compiled.
    pub new_shaders: NewShaders,
    /// What is shown of how pictures are made.
    #[serde(with = "crate::views")]
    pub view: renegaderender::View,
    pub vsync: bool,
    /// Whether the picture covers the whole window, whatever its shape is.
    pub fills: bool,
    /// In percent, with 100 as what the game wants.
    pub brightness: u32,
    pub contrast: u32,
    pub saturation: u32,
    /// How fast games go while the key for that is held, in percent.
    pub fast: u32,
    /// What the console says about itself.
    pub language: String,
    pub region: u32,
    /// What happens while another window is in use.
    pub pauses_away: bool,
    pub mutes_away: bool,
    /// Whether pictures are made between those of the program, and how many are shown for each one.
    pub smoothing: Smoothing,
    /// The user's own `Lossless.dll`.
    pub lossless: Option<PathBuf>,
    pub times: u32,
    pub behind: Behind,
    pub fullscreen: bool,
    pub network: Network,
    pub log: Detail,
    pub shows_speed: bool,
    /// Whether it is shown that shaders are being compiled.
    pub shows_shaders: bool,
    /// Small things that are told in a corner, such as that a picture was saved.
    pub shows_notices: bool,
    /// Whether the left mouse button is a finger on the touchscreen.
    pub mouse_touches: bool,
    /// How strongly gamepads vibrate, in percent.
    pub rumble: u32,
    /// Whether the console is in its dock, what somebody who plays alone holds, and how many play.
    pub docked: bool,
    pub hold: Hold,
    pub players: u32,
    pub animations: bool,
    pub bindings: Bindings,
    pub accounts: Accounts,
    pub figures: Vec<Figure>,
}

impl Settings {
    pub fn colors(&self) -> renegaderender::Colors {
        let &Settings { brightness, contrast, saturation, .. } = self;
        renegaderender::Colors { brightness, contrast, saturation }
    }

    /// What counts for everything that is drawn, and at once.
    pub fn apply(&self) {
        renegaderender::set_resolution(self.resolution);
        renegaderender::set_anisotropy(self.anisotropy);
        renegaderender::set_new_shaders(self.new_shaders.choice());
        renegaderender::set_view(self.view);
        renegadekernel::set_slow(self.behind.slow());
        renegadekernel::set_language(&self.language);
        renegadekernel::set_region(self.region);
        renegadekernel::set_docked(self.docked);
        renegadekernel::set_hold(self.hold.kind());
    }
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            folders: Vec::new(),
            volume: 100,
            resolution: 100,
            filter: Default::default(),
            sharpness: 80,
            api: Default::default(),
            card: None,
            anisotropy: 0,
            new_shaders: NewShaders::Smart,
            view: Default::default(),
            vsync: true,
            fills: false,
            brightness: 100,
            contrast: 100,
            saturation: 100,
            fast: 300,
            language: "en-US".into(),
            region: 1,
            pauses_away: false,
            mutes_away: false,
            smoothing: Smoothing::Off,
            lossless: None,
            times: 2,
            behind: Behind::Auto,
            fullscreen: false,
            network: Network::Off,
            log: Detail::Normal,
            shows_speed: false,
            shows_shaders: false,
            shows_notices: true,
            mouse_touches: true,
            rumble: 100,
            docked: false,
            hold: Hold::Console,
            players: 1,
            animations: true,
            bindings: Bindings::default(),
            accounts: Accounts::default(),
            figures: Vec::new(),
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
    pub favorites: BTreeSet<PathBuf>,
    /// Games with their own settings.
    pub games: HashMap<String, Own>,
    /// The game with its own settings that runs, and the usual ones.
    #[serde(skip)]
    running: Option<(String, Settings)>,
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

    /// Uses the settings of a game from now on, if it has some.
    pub fn enter(&mut self, game: String) {
        self.leave();
        let Some(mut own) = self.games.get(&game).cloned() else { return };
        if let Some((before, given)) = &self.given {
            // What was asked for on the command line counts more.
            let (before, given) = (own::of(before), own::of(given));
            own.retain(|name, _| before.get(name) == given.get(name));
        }
        let usual = self.settings.clone();
        self.settings = own::with(&usual, &own);
        self.running = Some((game, usual));
    }

    /// Uses the usual settings again.
    pub fn leave(&mut self) {
        self.games = self.games_now();
        self.settings = self.usual();
        self.running = None;
    }

    /// What was changed while a game with its own settings runs belongs to it, or to all games if it has none for that.
    fn usual(&self) -> Settings {
        match &self.running {
            Some((_, usual)) => own::with(&self.settings, &own::of(usual)),
            None => self.settings.clone(),
        }
    }

    fn games_now(&self) -> HashMap<String, Own> {
        let mut games = self.games.clone();
        if let Some((game, _)) = &self.running {
            let mut own = own::of(&self.settings);
            if let (Some((_, given)), Some(old)) = (&self.given, games.get(game)) {
                // What was only given for this time does not become the game's.
                let given = own::of(given);
                for (name, value) in old {
                    if own.get(name) == given.get(name) {
                        own.insert(name.clone(), value.clone());
                    }
                }
            }
            games.insert(game.clone(), own);
        }
        games
    }

    fn lasting(&self) -> Settings {
        let mut now = self.usual();
        if let Some((before, given)) = &self.given {
            now.resolution = if now.resolution == given.resolution { before.resolution } else { now.resolution };
            now.volume = if now.volume == given.volume { before.volume } else { now.volume };
            now.network = if now.network == given.network { before.network } else { now.network };
            now.log = if now.log == given.log { before.log } else { now.log };
            now.api = if now.api == given.api { before.api } else { now.api };
            now.fullscreen = if now.fullscreen == given.fullscreen { before.fullscreen } else { now.fullscreen };
            now.behind = if now.behind == given.behind { before.behind } else { now.behind };
            now.docked = if now.docked == given.docked { before.docked } else { now.docked };
            now.players = if now.players == given.players { before.players } else { now.players };
        }
        now
    }

    pub fn save(&self) {
        let lasting = Saved { settings: self.lasting(), played: self.played.clone(), games: self.games_now(), favorites: self.favorites.clone(), running: None, given: None };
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
    fn settings_of_a_game_only_count_while_it_runs() {
        let mut saved = Saved::default();
        saved.games.insert("1".into(), own::of(&Settings { resolution: 200, ..Settings::default() }));
        saved.enter("2".into());
        assert_eq!(saved.settings.resolution, 100);
        saved.enter("1".into());
        assert_eq!((saved.settings.resolution, saved.lasting().resolution), (200, 100));
        // One that games can have for themselves, and one that they cannot.
        (saved.settings.volume, saved.settings.pauses_away) = (30, true);
        assert_eq!((saved.lasting().volume, saved.lasting().pauses_away), (100, true));
        saved.leave();
        assert_eq!((saved.settings.volume, saved.settings.resolution), (100, 100));
        assert_eq!(own::with(&saved.settings, &saved.games["1"]).volume, 30);
        saved.give(|s| s.resolution = 50);
        saved.enter("1".into());
        assert_eq!(saved.settings.resolution, 50, "the command line counts more");
        saved.leave();
        assert_eq!(own::with(&saved.settings, &saved.games["1"]).resolution, 200);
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
