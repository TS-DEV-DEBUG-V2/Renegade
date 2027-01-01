// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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


//! What faces of players are drawn from: shapes of heads, hair and noses, and pictures of eyes and mouths. Games have
//! the code that puts them together, and read them from a file of the console. Only the form of that file is the same
//! here. Everything in it is made by this code from ellipses and curves, and looks the way we like.

use std::sync::atomic::{AtomicUsize, Ordering};

mod cuts;
mod eyes;
mod face;
mod hair;
mod head;
mod lines;
pub mod mesh;
pub mod model;
mod mouths;
mod packed;
pub mod painted;
mod picture;
mod things;

/// How fine everything is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Detail {
    Low,
    Mid,
    High,
}

/// All files.
pub fn files() -> Vec<(String, Vec<u8>)> {
    let pictures = [
        ("NXTextureLowLinear.dat", Detail::Low, false),
        ("NXTextureLowSRGB.dat", Detail::Low, true),
        ("NXTextureMidLinear.dat", Detail::Mid, false),
        ("NXTextureMidSRGB.dat", Detail::Mid, true),
    ];
    let pictures = pictures.map(|(name, detail, is_srgb)| (name, packed::pictures(detail, is_srgb)));
    let shapes = [("ShapeHigh.dat", Detail::High), ("ShapeMid.dat", Detail::Mid)];
    let shapes = shapes.map(|(name, detail)| (name, packed::shapes(detail)));
    pictures.into_iter().chain(shapes).map(|(name, file)| (name.to_string(), file)).collect()
}

/// Makes many of something at the same time, and gives them in order.
fn side_by_side<T: Send>(count: usize, make: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(count);
    let next = AtomicUsize::new(0);
    let work = || std::iter::from_fn(|| Some(next.fetch_add(1, Ordering::Relaxed)).filter(|&i| i < count)).map(|i| (i, make(i))).collect::<Vec<_>>();
    let mut all: Vec<_> = std::thread::scope(|scope| {
        let others: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
        let own = work();
        others.into_iter().flat_map(|t| t.join().expect("nothing in there fails")).chain(own).collect()
    });
    all.sort_unstable_by_key(|part| part.0);
    all.into_iter().map(|part| part.1).collect()
}

/// A number from 0 to 1 that is always the same for the same place, so that there are many different looks.
fn vary(number: usize, what: usize) -> f32 {
    let mixed = (number as u32 + 1).wrapping_mul(0x9e37_79b1) ^ (what as u32 + 1).wrapping_mul(0x85eb_ca77);
    let mixed = (mixed ^ mixed >> 15).wrapping_mul(0x2c1b_3c6d);
    ((mixed ^ mixed >> 13) % 1000) as f32 / 999.0
}
