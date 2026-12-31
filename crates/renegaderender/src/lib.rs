// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lib.rs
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

//! Graphics, through the WebGPU API only.

mod ahead;
mod colors;
mod compilers;
mod debug;
mod filter;
mod frames;
mod fsr;
mod hosts;
mod motion;
pub mod lossless;
mod rife;
mod present;
mod render;
mod tweaks;

pub use frames::{Frames, Method, MOST_TIMES};
pub use ahead::{texture_of, AheadRenderer};
pub use colors::Colors;
pub use debug::{set_view, View};
pub use filter::Filter;
pub use hosts::{available, backends, choose, Api};
pub use tweaks::{set_anisotropy, set_new_shaders, NewShaders};
pub use present::Presenter;
pub use render::{building, Building, open, set_resolution, Builder, Gpu, GpuRenderer};
pub use wgpu;


