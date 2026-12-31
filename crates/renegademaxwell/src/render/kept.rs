// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/render/kept.rs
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

//! Data that stays the same from picture to picture, like the shape of a house. The renderer gives it a place of its own on
//! the host's GPU once it comes a second time, and then nobody has to copy it any more.

use std::any::Any;
use std::ops::Deref;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

/// Bytes that are in a storage buffer of the renderer instead.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shared {
    /// The place that names the buffer, and where in it they start.
    pub place: u64,
    pub from: u32,
    /// Where they go, and how many.
    pub to: u32,
    pub size: u32,
}

#[derive(Default)]
pub struct Kept {
    data: Vec<u8>,
    /// What the renderer puts over the data.
    parts: Vec<Shared>,
    /// How often it came again.
    uses: AtomicU32,
    /// The last picture that it was in, and in how many it was before.
    picture: AtomicU32,
    pictures: AtomicU32,
    /// What the renderer made of it. Goes away together with this.
    host: OnceLock<Box<dyn Any + Send + Sync>>,
}

impl Kept {
    pub fn with_parts(data: Vec<u8>, parts: Vec<Shared>) -> Kept {
        Kept { data, parts, ..Default::default() }
    }

    pub fn parts(&self) -> &[Shared] {
        &self.parts
    }

    /// Says that this is used once more.
    pub fn again(&self) {
        self.uses.fetch_add(1, Ordering::Relaxed);
    }

    /// Notes that this is in a picture. Returns whether it was in at least so many others. Only for one thread.
    pub fn lasts(&self, picture: u32, least: u32) -> bool {
        if self.picture.swap(picture, Ordering::Relaxed) != picture {
            self.pictures.fetch_add(1, Ordering::Relaxed);
        }
        self.pictures.load(Ordering::Relaxed) > least
    }

    /// What the renderer has for this. `None` if it is not worth it yet, as it did not come again this often.
    pub fn on_host<T: Any + Send + Sync>(&self, least: u32, make: impl FnOnce(&[u8]) -> T) -> Option<&T> {
        if self.uses.load(Ordering::Relaxed) < least {
            return None;
        }
        self.host.get_or_init(|| Box::new(make(&self.data))).downcast_ref()
    }
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} bytes", self.data.len())
    }
}

impl Deref for Kept {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.data
    }
}

impl From<Vec<u8>> for Kept {
    fn from(data: Vec<u8>) -> Kept {
        Kept { data, ..Default::default() }
    }
}

/// Numbers of vertices, as the host reads them.
pub fn numbers(all: &[u32]) -> Arc<Kept> {
    let mut data = Vec::with_capacity(all.len() * 4);
    all.iter().for_each(|n| data.extend_from_slice(&n.to_le_bytes()));
    Arc::new(data.into())
}

#[test]
fn only_what_comes_again_is_kept() {
    let data = numbers(&[1, 2]);
    assert_eq!(data[..], [1, 0, 0, 0, 2, 0, 0, 0]);
    assert!(data.on_host(1, |d| d.len()).is_none());
    data.again();
    assert_eq!(data.on_host(1, |d| d.len()), Some(&8));
    assert_eq!(data.on_host(1, |_| 0usize), Some(&8), "made only once");
}
