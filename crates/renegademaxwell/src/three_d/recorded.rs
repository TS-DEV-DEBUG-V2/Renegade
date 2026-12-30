// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/recorded.rs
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

//! What goes into the jobs that record points: the points in the order of the draw, and their attributes. For something
//! that moves, only the constants change from picture to picture, so all of this can stay with the host.

use rustc_hash::FxHashMap;

use super::meshes::List;
use super::*;
use shader::FEEDBACK_HEADER;

type Header = [u32; FEEDBACK_HEADER];

struct Entry {
    data: Arc<Kept>,
    /// These stay, so that no others can have the same place in memory.
    _parts: (Arc<List>, Arc<Kept>),
    is_used: bool,
}

/// The buffers made so far, by the places of their parts in memory.
#[derive(Default)]
pub(super) struct Inputs {
    known: FxHashMap<(usize, usize, Header), Entry>,
    uses: u32,
}

impl Inputs {
    pub fn get(&mut self, header: Header, list: &Arc<List>, vertices: &Arc<Kept>) -> Arc<Kept> {
        const SWEEP: u32 = 1 << 12;
        self.uses += 1;
        if self.uses % SWEEP == 0 {
            self.known.retain(|_, e| std::mem::take(&mut e.is_used));
        }
        let key = (Arc::as_ptr(list) as usize, Arc::as_ptr(vertices) as usize, header);
        if let Some(entry) = self.known.get_mut(&key) {
            entry.is_used = true;
            entry.data.again();
            return entry.data.clone();
        }
        let mut data = Vec::with_capacity(header.len() * 4 + list.indices.len() + vertices.len());
        header.iter().for_each(|v| data.extend_from_slice(&v.to_le_bytes()));
        data.extend_from_slice(&list.indices);
        data.extend_from_slice(vertices);
        let data: Arc<Kept> = Arc::new(data.into());
        self.known.insert(key, Entry { data: data.clone(), _parts: (list.clone(), vertices.clone()), is_used: true });
        data
    }
}
