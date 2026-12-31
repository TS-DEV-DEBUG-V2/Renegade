// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/lossless.rs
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

//! Frame generation with the user's own `Lossless.dll`, which comes with Lossless Scaling. Nothing of it is part of Renegade:
//! the user says where the file is, and its shaders are read from there each time. The program itself is not needed.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use renegaderender::lossless::{Lossless, Shaders};
use renegaderender::wgpu;

const DLL: &str = "Lossless.dll";
/// The real one has 6 MB. Nobody should wait for something else that is huge.
const MOST_BYTES: u64 = 64 << 20;

/// What the user chose, until the settings take it.
static CHOSEN: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn chosen() -> Option<PathBuf> {
    CHOSEN.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Asks for the DLL in a window of the host.
pub fn choose(context: &egui::Context) {
    static IS_OPEN: AtomicBool = AtomicBool::new(false);
    if IS_OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let context = context.clone();
    std::thread::spawn(move || {
        let dialog = rfd::FileDialog::new().set_title("Your own Lossless.dll").add_filter(DLL, &["dll"]);
        if let Some(file) = dialog.pick_file() {
            *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
        }
        IS_OPEN.store(false, Ordering::Release);
        context.request_repaint();
    });
}

enum Step {
    Loading,
    /// Until it is taken.
    Ready(Box<Lossless>),
    Works,
    Failed(String),
}

/// The file that was tried last, and how far that is.
static TRIED: Mutex<Option<(PathBuf, Step)>> = Mutex::new(None);

fn read(dll: &Path) -> Result<Shaders, String> {
    let size = std::fs::metadata(dll).map_err(|_| format!("{DLL} is not there any more"))?.len();
    if size > MOST_BYTES {
        return Err(format!("This is not {DLL}"));
    }
    Shaders::read(&std::fs::read(dll).map_err(|error| format!("{DLL} cannot be read: {error}"))?)
}

/// Starts to load a DLL, unless that was done already. `done` is called at the end.
pub fn load(dll: &Path, device: &wgpu::Device, done: impl FnOnce() + Send + 'static) {
    let mut tried = TRIED.lock().unwrap_or_else(PoisonError::into_inner);
    if tried.as_ref().is_some_and(|t| t.0 == dll) {
        return;
    }
    *tried = Some((dll.into(), Step::Loading));
    let (dll, device) = (dll.to_path_buf(), device.clone());
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let step = match read(&dll).and_then(|shaders| Lossless::new(&device, &shaders)) {
            Ok(lossless) => {
                renegadelog::info!(Gpu, "Lossless.dll is ready after {} ms", start.elapsed().as_millis());
                Step::Ready(Box::new(lossless))
            }
            Err(why) => {
                renegadelog::warn!(Gpu, "{why}. Renegade's own frame generation is used instead");
                Step::Failed(why)
            }
        };
        // Another one may have been chosen by now.
        if let Some(tried) = TRIED.lock().unwrap_or_else(PoisonError::into_inner).as_mut().filter(|t| t.0 == dll) {
            tried.1 = step;
        }
        done();
    });
}

/// What was loaded, once.
pub fn ready() -> Option<Lossless> {
    let mut tried = TRIED.lock().unwrap_or_else(PoisonError::into_inner);
    let step = &mut tried.as_mut()?.1;
    if !matches!(step, Step::Ready(_)) {
        return None;
    }
    match std::mem::replace(step, Step::Works) {
        Step::Ready(lossless) => Some(*lossless),
        _ => None,
    }
}

/// How it is with this DLL, for the settings.
pub fn note(dll: Option<&Path>) -> String {
    let Some(dll) = dll else { return "Supply your own DLL. It comes with Lossless Scaling, which you can buy on Steam.".into() };
    let tried = TRIED.lock().unwrap_or_else(PoisonError::into_inner);
    match tried.as_ref().filter(|t| t.0 == dll).map(|t| &t.1) {
        Some(Step::Failed(why)) => format!("{why}. Until then Renegade makes the pictures itself."),
        Some(Step::Ready(_) | Step::Works) => "Your DLL works.".into(),
        _ => "Loading your DLL...".into(),
    }
}

#[test]
fn says_what_is_missing() {
    assert!(note(None).starts_with("Supply your own DLL"));
    let missing = std::env::temp_dir().join(format!("renegade-{}-none.dll", std::process::id()));
    assert!(read(&missing).is_err_and(|why| why.contains("not there")));
    std::fs::write(&missing, "MZ and nothing else").unwrap();
    assert!(read(&missing).is_err());
    std::fs::remove_file(&missing).unwrap();
}
