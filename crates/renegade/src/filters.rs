// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/filters.rs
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

//! How the names of filters are saved.

use renegaderender::Filter;
use serde::{Deserialize, Deserializer, Serializer};

const NAMES: [(Filter, &str); 4] =
    [(Filter::Smooth, "smooth"), (Filter::Sharp, "sharp"), (Filter::Fsr, "fsr"), (Filter::Pixels, "pixels")];

pub fn serialize<S: Serializer>(filter: &Filter, to: S) -> Result<S::Ok, S::Error> {
    let name = NAMES.iter().find(|n| n.0 == *filter).map_or("smooth", |n| n.1);
    to.serialize_str(name)
}

/// Names that a later version may have are not a reason to lose all other settings.
pub fn deserialize<'d, D: Deserializer<'d>>(from: D) -> Result<Filter, D::Error> {
    let name = String::deserialize(from)?;
    Ok(NAMES.iter().find(|n| n.1 == name).map_or_else(Filter::default, |n| n.0))
}

#[test]
fn filters_keep_their_names() {
    #[derive(serde::Serialize, Deserialize)]
    struct One(#[serde(with = "crate::filters")] Filter);
    for filter in Filter::ALL {
        let text = serde_json::to_string(&One(filter)).unwrap();
        assert_eq!(serde_json::from_str::<One>(&text).unwrap().0, filter);
    }
    assert_eq!(serde_json::from_str::<One>("\"other\"").unwrap().0, Filter::Smooth);
}
