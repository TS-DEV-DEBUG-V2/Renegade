// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/apis.rs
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

//! How the names of graphics interfaces are saved.

use renegaderender::Api;
use serde::{Deserialize, Deserializer, Serializer};

fn key(api: Api) -> &'static str {
    match api {
        Api::Auto => "auto",
        Api::Vulkan => "vulkan",
        Api::Dx12 => "dx12",
        Api::Metal => "metal",
        Api::OpenGl => "opengl",
    }
}

/// The one with this name, as it is also given on the command line.
pub fn named(name: &str) -> Option<Api> {
    Api::ALL.into_iter().find(|api| key(*api) == name)
}

pub fn serialize<S: Serializer>(api: &Api, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(key(*api))
}

pub fn deserialize<'d, D: Deserializer<'d>>(from: D) -> Result<Api, D::Error> {
    Ok(named(&String::deserialize(from)?).unwrap_or_default())
}

#[test]
fn every_api_has_its_own_name() {
    for api in Api::ALL {
        assert_eq!(named(key(api)), Some(api));
    }
    assert_eq!(named("glide"), None);
}
