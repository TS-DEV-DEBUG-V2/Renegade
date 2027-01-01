// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/figures.rs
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

//! The figures that the user made. They are kept with the settings, and programs can read them.

use std::hash::{BuildHasher, Hasher, RandomState};

use renegadekernel::{Mii, MiiPart as Part, MOST_MIIS};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Figure {
    /// 16 bytes as digits.
    pub id: String,
    pub name: String,
    /// A number for each part, as programs get them.
    pub look: Vec<u8>,
}

/// Each of these starts with other random numbers.
fn random() -> u64 {
    RandomState::new().build_hasher().finish()
}

impl Figure {
    /// One with usual looks.
    pub fn new() -> Figure {
        let id = (random() as u128) << 64 | random() as u128 | 1;
        Figure { id: format!("{id:032x}"), name: "Mii".into(), look: Mii::new([1; 16], "").look().to_vec() }
    }

    /// `None` if somebody broke the settings.
    pub fn mii(&self) -> Option<Mii> {
        let id = u128::from_str_radix(&self.id, 16).ok().filter(|&id| id != 0)?;
        let name = if self.name.trim().is_empty() { "Mii" } else { self.name.trim() };
        Some(Mii::new(id.to_be_bytes(), name).with(&self.look))
    }

    /// Takes other looks. `choices` has the values that can be chosen for each part.
    pub fn surprise(&mut self, choices: &[(Part, Vec<u8>)]) {
        let Some(mut mii) = self.mii() else { return };
        for (part, values) in choices.iter().filter(|c| !c.1.is_empty()) {
            mii.set(*part, values[(random() % values.len() as u64) as usize]);
        }
        self.look = mii.look().to_vec();
    }
}

/// For the console.
pub fn miis(all: &[Figure]) -> Vec<Mii> {
    all.iter().filter_map(Figure::mii).take(MOST_MIIS).collect()
}

/// Keeps what a program made of the figures. Those that it does not know, as they are broken, go.
pub fn take(all: &mut Vec<Figure>, miis: &[Mii]) {
    *all = miis.iter().map(|mii| {
        let old = all.iter().find(|f| f.mii().is_some_and(|m| m.id == mii.id));
        let id = old.map_or_else(|| format!("{:032x}", u128::from_be_bytes(mii.id)), |f| f.id.clone());
        Figure { id, name: mii.name.clone(), look: mii.look().to_vec() }
    }).collect();
}

#[test]
fn programs_can_change_figures() {
    let mut all = vec![Figure::new(), Figure::new()];
    let (before, mut miis) = (all.clone(), miis(&all));
    take(&mut all, &miis);
    assert_eq!(all, before);
    miis.remove(0);
    miis.push(Mii::new([7; 16], "New"));
    take(&mut all, &miis);
    assert_eq!((all.len(), &all[0], &all[1].name[..]), (2, &before[1], "New"));
    assert_eq!(all[1].mii(), Some(miis[1].clone()));
}

#[test]
fn broken_settings_do_no_harm() {
    let good = Figure::new();
    let no_number = Figure { id: "../x".into(), ..good.clone() };
    let wild = Figure { look: vec![255; 300], ..good.clone() };
    let empty = Figure { look: Vec::new(), ..good.clone() };
    let all = miis(&[good.clone(), no_number, wild, empty]);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0], all[2]);
    assert!(all[1].get(Part::Hair) <= Mii::limits(Part::Hair).2);
}
