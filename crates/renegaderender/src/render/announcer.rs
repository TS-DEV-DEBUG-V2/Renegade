// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/announcer.rs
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

//! Asks for the pipelines of draws as soon as the guest makes them, while the renderer is still busy with older ones.

use renegademaxwell::render::Job;
use rustc_hash::FxHashSet;

use super::*;

pub(crate) struct Announcer {
    builder: Arc<Builder>,
    /// What the pass will be drawn on, in the same way as the renderer goes through them.
    targets: Vec<Option<Target>>,
    depth: Option<(u64, [u32; 2])>,
    known: FxHashSet<(usize, DrawRecipe)>,
    /// What the last draw needed, which is often the same.
    last: Option<(usize, DrawRecipe)>,
}

impl Announcer {
    pub fn new(builder: Arc<Builder>) -> Announcer {
        Announcer { builder, targets: Vec::new(), depth: None, known: FxHashSet::default(), last: None }
    }

    fn begin(&mut self, targets: &[Option<Target>], depth: Option<(u64, [u32; 2])>) {
        if self.targets != targets || depth.is_some() && self.depth != depth {
            self.targets.clear();
            self.targets.extend_from_slice(targets);
            self.depth = depth;
        }
    }

    pub fn clear(&mut self, clear: &Clear) {
        let at = clear.depth.map(|d| (d.0, d.1)).or(clear.stencil.map(|s| (s.0, s.1)));
        let Some(size) = clear.target.map(|t| [t.width, t.height]).or(at.map(|a| a.1)) else { return };
        let targets = [clear.target];
        self.begin(if clear.target.is_some() { &targets } else { &[] }, at.map(|(at, _)| (at, size)));
    }

    /// If this is wrong about the pass, there only is a pipeline too many.
    pub fn draw(&mut self, draw: &Draw) {
        self.begin(&draw.targets, draw.depth.map(|d| (d.at, draw.size)));
        let recipe = recipe(draw.state.clone(), &self.targets, draw.depth, self.depth.is_some(), draw.instanced);
        let key = (Arc::as_ptr(&draw.program) as usize, recipe);
        if self.last.as_ref() == Some(&key) {
            return;
        }
        if !self.known.contains(&key) {
            self.builder.request(&draw.program, Recipe::Draw(key.1.clone()));
            self.known.insert(key.clone());
        }
        self.last = Some(key);
    }

    pub fn job(&mut self, job: &Job) {
        self.builder.request(&job.program, Recipe::Job);
    }
}
