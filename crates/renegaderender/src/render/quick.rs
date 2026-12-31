// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/quick.rs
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

//! Finds groups of resources again without making another handle for each resource, which adds up with thousands of draws.

use std::hash::{Hash, Hasher};

use rustc_hash::FxHasher;

use super::groups::Part;
use super::*;

/// A number for a group, which has everything but samplers. Others can have the same one, though that hardly happens.
pub(super) fn number(layout: &wgpu::BindGroupLayout, resources: &[Resource], uniforms: &sending::Place) -> u64 {
    let mut hasher = FxHasher::default();
    layout.hash(&mut hasher);
    for resource in resources.iter().filter(|r| !matches!(r, Resource::Sampler(_))) {
        match resource {
            Resource::Uniform(_, size) => (0u8, &uniforms.buffer, size).hash(&mut hasher),
            Resource::Constants(buffer, size) => (0u8, buffer, size).hash(&mut hasher),
            Resource::Texture(view) => (1u8, view).hash(&mut hasher),
            Resource::Sampler(_) => {}
            Resource::Storage(buffer) => (3u8, buffer).hash(&mut hasher),
        }
    }
    hasher.finish()
}

/// Whether a group was made of the same.
pub(super) fn is_same(parts: &[Part], resources: &[Resource], uniforms: &sending::Place) -> bool {
    let is_same = |(part, resource): (&Part, &Resource)| match (part, resource) {
        (Part::Uniform(buffer, size), Resource::Uniform(_, other)) => size == other && *buffer == uniforms.buffer,
        (Part::Uniform(buffer, size), Resource::Constants(own, other)) => size == other && buffer == own,
        (Part::Texture(a), Resource::Texture(b)) => a == b,
        (Part::Storage(a), Resource::Storage(b)) => a == b,
        _ => false,
    };
    let mut others = resources.iter().filter(|r| !matches!(r, Resource::Sampler(_)));
    parts.iter().all(|part| others.next().is_some_and(|other| is_same((part, other)))) && others.next().is_none()
}

/// Where each draw has its constants.
pub(super) fn offsets(resources: &[Resource], uniforms: &sending::Place) -> Vec<u32> {
    let place = |resource: &Resource| match resource {
        Resource::Uniform(at, _) => Some((uniforms.at + *at as u64) as u32),
        Resource::Constants(..) => Some(0),
        _ => None,
    };
    resources.iter().filter_map(place).collect()
}
