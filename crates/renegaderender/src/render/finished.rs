// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/finished.rs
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

//! What the host's driver made of the pipelines, in its own form. A driver can take many seconds for one large shader, and
//! with this it only does so once, and not at every start. It is only right for the same graphics card and driver, which
//! the driver itself checks.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Names the file after the one of the programs.
const ENDING: &str = "host";
/// What a file starts with, followed by the hash of the rest. Drivers do not look closely at what they get.
const MAGIC: &[u8; 8] = b"RNGDHST1";
const HEADER: usize = 16;

pub(super) struct Finished {
    pub cache: Option<wgpu::PipelineCache>,
    file: Option<PathBuf>,
    /// Pipelines that are not in the file yet.
    new: AtomicUsize,
    /// The hash of what is in the file. Only one thread writes.
    written: Mutex<Option<u64>>,
}

fn sum(data: &[u8]) -> u64 {
    renegademaxwell::fingerprint(data)
}

/// The driver's data from a file, if it is all there.
fn read(file: &Path) -> Option<Vec<u8>> {
    let mut all = fs::read(file).ok()?;
    let is_right = all.len() > HEADER && all[..8] == *MAGIC && all[8..HEADER] == sum(&all[HEADER..]).to_le_bytes();
    is_right.then(|| all.split_off(HEADER))
}

fn write(file: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut all = Vec::with_capacity(HEADER + data.len());
    all.extend_from_slice(MAGIC);
    all.extend_from_slice(&sum(data).to_le_bytes());
    all.extend_from_slice(data);
    // Never half of it, even if the computer goes off.
    let part = file.with_extension("part");
    fs::write(&part, all)?;
    fs::rename(part, file)
}

impl Finished {
    /// `programs` is the file with the programs that the pipelines are made of.
    pub fn open(device: &wgpu::Device, programs: Option<&Path>) -> Finished {
        let file = programs.map(|p| PathBuf::from(format!("{}.{ENDING}", p.display())));
        let can = device.features().contains(wgpu::Features::PIPELINE_CACHE);
        let data = file.as_ref().filter(|_| can).and_then(|file| read(file));
        let written = Mutex::new(data.as_deref().map(sum));
        let cache = file.as_ref().filter(|_| can).map(|_| {
            let label = Some("finished");
            // SAFETY: the sum shows that the data is what the driver gave before, and it is made anew if it does not fit.
            unsafe { device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label, data: data.as_deref(), fallback: true }) }
        });
        Finished { cache, file, new: AtomicUsize::new(0), written }
    }

    /// Counts a pipeline that was built.
    pub fn add(&self) {
        self.new.fetch_add(1, Ordering::Relaxed);
    }

    /// Writes the file if at least `least` pipelines are new.
    pub fn keep(&self, least: usize) {
        let (Some(cache), Some(file)) = (&self.cache, &self.file) else { return };
        let Ok(mut written) = self.written.try_lock() else { return };
        if self.new.load(Ordering::Relaxed) < least.max(1) {
            return;
        }
        self.new.store(0, Ordering::Relaxed);
        let start = std::time::Instant::now();
        let Some(data) = cache.get_data() else { return };
        // Those that came out of the file count as new too.
        let now = Some(sum(&data));
        if *written == now {
            return renegadelog::debug!(Gpu, "All finished pipelines are in the file already");
        }
        match write(file, &data) {
            Ok(()) => {
                *written = now;
                renegadelog::debug!(Gpu, "Kept {} KB of finished pipelines in {} ms", data.len() / 1024, start.elapsed().as_millis());
            }
            Err(error) => renegadelog::warn!(Gpu, "Finished pipelines cannot be kept: {error}"),
        }
    }
}

#[test]
fn only_whole_files_are_used() {
    let file = std::env::temp_dir().join(format!("renegade-finished-{}", std::process::id()));
    write(&file, b"what a driver says").unwrap();
    assert_eq!(read(&file).as_deref(), Some(&b"what a driver says"[..]));
    let mut all = fs::read(&file).unwrap();
    *all.last_mut().unwrap() ^= 1;
    fs::write(&file, &all).unwrap();
    assert_eq!(read(&file), None);
    fs::write(&file, &all[..10]).unwrap();
    assert_eq!(read(&file), None);
    fs::remove_file(&file).unwrap();
    assert_eq!(read(&file), None);
}
