// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/counted.rs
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

//! Draws whose number of instances is in memory. Programs let compute jobs decide what can be seen, such as each tree of
//! a forest, and those write the number there. The renderer takes it from its own copy, so nobody has to wait for it.

use super::*;

/// Where the number is, for the draw that is being made.
#[derive(Default)]
pub(super) struct Counted {
    at: Option<(Storage, u64)>,
    /// The first instance can be written by the same job as the count.
    first: Option<Shared>,
    /// That draw needs to know the number.
    is_needed: bool,
}

impl Counted {
    /// The macro copied the old first instance into the driver constants before
    /// the job ran. Overlay just that word when the renderer sends this draw.
    pub(super) fn driver_constants(&self, base: Arc<Kept>) -> Arc<Kept> {
        let Some(first) = self.first.filter(|p| p.to as usize + 4 <= base.len()) else { return base };
        let mut parts = base.parts().to_vec();
        parts.push(first);
        Arc::new(Kept::with_parts(base.to_vec(), parts))
    }

    /// For each draw of the host. Only the first one has to bring new contents.
    pub fn take(&mut self) -> Option<(Storage, u64)> {
        let next = self.at.as_ref().map(|(buffer, from)| (Storage { data: None, parts: Vec::new(), patch: None, ..buffer.clone() }, *from));
        std::mem::replace(&mut self.at, next)
    }

    /// Whether only the GPU knows how often the draw that is being made happens.
    pub fn has_number(&self) -> bool {
        self.at.is_some()
    }

    /// Whether the draw that is being made cannot be done without the number.
    pub fn cannot(&mut self) -> bool {
        self.is_needed = self.at.is_some();
        self.is_needed
    }
}

/// In the indirect command the count is word 1. The first instance is
/// word 3, or word 4 when an indexed draw also has a base vertex.
fn first_instance(place: u64, size: u32, count: u64, indexed: bool) -> Option<Shared> {
    // Vertex driver constants, just after the base vertex.
    const FIRST_INSTANCE: u32 = 0x644;
    let from = u32::try_from(count).ok()?.checked_add(if indexed { 12 } else { 8 })?;
    (from.checked_add(4)? <= size).then_some(Shared { place, from, to: FIRST_INSTANCE, size: 4 })
}

impl ThreeD {
    /// Draws as many instances as a word at an address says.
    pub fn draw_counted(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool, at: u64) {
        if host.renderer().is_none() {
            return;
        }
        self.release(host);
        if let Some(buffer) = self.with_count(host, at) {
            let first = first_instance(buffer.0.at, buffer.0.size, buffer.1, indexed);
            self.counted = Counted { at: Some(buffer), first, is_needed: false };
            self.draw(r, host, indexed);
            self.release(host);
            if !std::mem::take(&mut self.counted).is_needed {
                return;
            }
            renegadelog::once!(Debug, Gpu, "Some draws have to wait for their number of instances");
        }
        self.settle_for(host, [(at, 4)]);
        const MOST: u32 = 1 << 16;
        let mut count = [0; 4];
        host.read(at, &mut count);
        let first = self.instance;
        for i in 0..u32::from_le_bytes(count).min(MOST) {
            self.instance = first.wrapping_add(i);
            self.draw(r, host, indexed);
        }
    }

    /// The buffer that a shader wrote the number to, and where in there it is.
    fn with_count(&mut self, host: &mut dyn Host, at: u64) -> Option<(Storage, u64)> {
        let place = host.locate(at).filter(|place| place % 4 == 0)?;
        let (start, size) = self.storage.holding(place, 4)?;
        let from = place - start;
        // The same place, unless what is around it is somewhere else for this address.
        let buffer = at.checked_sub(from).filter(|&at| host.locate(at) == Some(start))?;
        Some((self.buffer(host, buffer, start, size, false)?, from))
    }
}

#[test]
fn indirect_draw_uses_its_own_first_instance() {
    let first = first_instance(0x1000, 52, 36, true).unwrap();
    assert_eq!(first, Shared { place: 0x1000, from: 48, to: 0x644, size: 4 });
    assert_eq!(first_instance(0x1000, 48, 36, false).unwrap().from, 44);
    assert!(first_instance(0x1000, 48, 36, true).is_none());
    assert!(first_instance(0x1000, 52, u64::MAX, false).is_none());

    let counted = Counted { first: Some(first), ..Default::default() };
    let short = Arc::new(Kept::from(vec![0; 0x644]));
    assert!(Arc::ptr_eq(&short, &counted.driver_constants(short.clone())));
    let other = Shared { place: 0x2000, from: 0, to: 4, size: 8 };
    let base = Arc::new(Kept::with_parts(vec![0; 0x648], vec![other]));
    let draw = counted.driver_constants(base.clone());
    assert_eq!(draw.parts(), &[other, first]);
    assert_eq!(base.parts(), &[other]);
}
