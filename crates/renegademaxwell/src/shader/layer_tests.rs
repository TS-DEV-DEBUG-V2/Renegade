// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/layer_tests.rs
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

//! Checks where the short texture instructions take the layer and the place from.

use super::more_tests::run;
use super::*;

const DONE: u64 = 0xe300 << 48 | 7 << 16 | 15;

/// The landscape of large worlds picks its ground from a layered map with this instruction. With the
/// wrong registers, sand is where grass should be.
#[test]
fn a_layered_pixel_has_its_whole_place_in_the_second_registers() {
    // r18 has the layer, and r0 and r1 the place.
    let fetch = 0xd200u64 << 48 | 8 << 53 | 4 << 50 | 7 << 16 | 4 << 28 | 18 << 8 | 26;
    let wgsl = run(Stage::Fragment, &[fetch, DONE]).unwrap();
    let place = "vec3i(bitcast<i32>(r0), bitcast<i32>(r1), 0), (r18 & 0xffffu)";
    assert!(wgsl.contains(place), "{wgsl}");
}

/// Sampling differs: only the last part of the place is in the second register.
#[test]
fn a_layered_sample_has_its_place_in_both_registers() {
    let sample = 0xd000u64 << 48 | 7 << 53 | 4 << 50 | 7 << 16 | 4 << 28 | 5 << 20 | 18 << 8 | 26;
    let wgsl = run(Stage::Fragment, &[sample, DONE]).unwrap();
    assert!(wgsl.contains("vec3f(bitcast<f32>(r19), bitcast<f32>(r5), 0.5), (r18 & 0xffffu)"), "{wgsl}");
}
