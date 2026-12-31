// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/mods.rs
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

//! The mods that someone has for a game. Those that cannot be used are left out, and the game starts without them.

pub mod bring;

use renegadeloader::mods::{self, Patches};
use renegadeloader::package::Package;
use renegadeloader::Module;

use crate::data;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The patches of all mods that are turned on.
#[derive(Default)]
pub struct Mods {
    patches: Vec<(String, Patches)>,
}

impl Mods {
    /// Puts the files of all mods into a game.
    pub fn of(game: &mut Package) -> Result<Mods> {
        let Some(npdm) = game.programs.iter().find(|p| p.0 == "main.npdm") else { return Ok(Mods::default()) };
        let npdm = npdm.1.bytes(0, npdm.1.size())?;
        let Ok(npdm) = renegadeloader::npdm(&npdm) else { return Ok(Mods::default()) };
        let (mut patches, mut files) = (Vec::new(), Vec::new());
        for one in mods::find(&data::mods(npdm.program_id)).into_iter().filter(|m| m.is_on) {
            let name = &one.name;
            let wrong = |error: std::io::Error| renegadelog::warn!(Loader, "The mod \"{name}\" cannot be read: {error}");
            let mut count = 0;
            if one.has_data {
                match one.data() {
                    Ok(all) => {
                        count = all.len();
                        files.extend(all);
                    }
                    Err(error) => wrong(error),
                }
            }
            let mut programs = Vec::new();
            if one.has_programs {
                programs = one.replace(&mut game.programs).map_err(wrong).unwrap_or_default();
                if let Ok(all) = one.patches().map_err(wrong) {
                    all.wrong.iter().for_each(|w| renegadelog::warn!(Loader, "The mod \"{name}\" has a bad patch: {w}"));
                    patches.push((name.clone(), all));
                }
            }
            let programs = if programs.is_empty() { String::new() } else { format!(", new {}", programs.join(", ")) };
            renegadelog::info!(Loader, "With the mod \"{name}\": {count} files{programs}");
        }
        if !files.is_empty() {
            match game.data.take() {
                Some(old) => {
                    let (new, left_out) = old.with(files).map_err(|e| format!("the game's data does not take mods: {e}"))?;
                    left_out.iter().for_each(|f| renegadelog::warn!(Loader, "The mods' file {f} has the name of a folder"));
                    game.data = Some(new);
                }
                None => renegadelog::warn!(Loader, "The game has no data that mods could change"),
            }
        }
        Ok(Mods { patches })
    }

    /// Changes a program before it is loaded.
    pub fn patch(&self, module: &mut Module, program: &str) {
        for (name, patches) in &self.patches {
            let (done, outside) = patches.apply(module);
            if done != 0 {
                renegadelog::info!(Loader, "The mod \"{name}\" made {done} changes to {program}");
            }
            if outside != 0 {
                renegadelog::warn!(Loader, "{outside} changes of the mod \"{name}\" do not fit into {program}");
            }
        }
    }
}
