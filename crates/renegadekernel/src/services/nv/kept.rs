// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/nv/kept.rs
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

//! What the driver knows, for `crate::states`. The GPU's own part of it is with the two threads that do its work.

use std::sync::mpsc::sync_channel;

use super::*;
use crate::services::gpu::{Finished, Job, Stand};

/// The driver at some time.
pub(crate) struct Kept {
    files: Vec<Option<Device>>,
    maps: Vec<Option<MapObject>>,
    spaces: Vec<Arc<Space>>,
    channels: Vec<Option<Submitter>>,
    syncpoints: Syncpoints,
    waits: [Wait; Nv::SLOTS],
    events: HashMap<(u32, u32), Object>,
    values: Vec<u32>,
    /// Decoders go on from where they are, so a film can look wrong until its next whole picture.
    places: Arc<films::Places>,
    devices: HashMap<u32, films::Kind>,
    stand: Arc<Stand>,
}

impl Nv {
    /// Everything that was submitted has to be done.
    pub(crate) fn keep(&mut self) -> Kept {
        let (done, stand) = sync_channel(1);
        self.gpu.send(Job::Keep(None, done));
        Kept {
            files: self.files.clone(),
            maps: self.maps.clone(),
            spaces: self.spaces.clone(),
            channels: self.channels.clone(),
            syncpoints: self.syncpoints.clone(),
            waits: self.waits,
            events: self.events.clone(),
            places: self.films.places.clone(),
            devices: self.films.devices.clone(),
            stand: Arc::new(stand.recv().unwrap_or_default()),
            values: (0..SYNCPOINTS as u32).map(|id| self.gpu.value(id)).collect(),
        }
    }

    /// Has to come after guest memory is what it was.
    pub(crate) fn go_back(&mut self, to: &Kept) {
        let (done, waits) = sync_channel(1);
        self.gpu.send(Job::GoBack(to.stand.clone(), done));
        let _ = waits.recv();
        self.files = to.files.clone();
        self.maps = to.maps.clone();
        self.spaces = to.spaces.clone();
        self.channels = to.channels.clone();
        self.syncpoints = to.syncpoints.clone();
        self.waits = to.waits;
        self.events = to.events.clone();
        self.films.places = to.places.clone();
        self.films.devices = to.devices.clone();
        self.gpu.set_values(&to.values);
    }

    /// Waits until the GPU has done everything. `false` if that takes too long.
    pub(crate) fn wait_for_gpu(&self) -> bool {
        const MOST: std::time::Duration = std::time::Duration::from_secs(10);
        let start = Instant::now();
        while self.gpu.is_busy() || self.films.is_busy() {
            if start.elapsed() > MOST || self.gpu.is_broken() {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        true
    }
}

impl Gpu {
    /// The number of a picture that nobody will ever see, for one that is gone.
    pub(crate) fn lost_picture(&mut self) -> u64 {
        self.finished_ticket(Finished::LeftOut)
    }
}
