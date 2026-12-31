// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/compilers.rs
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

//! Finds Microsoft's newer shader compiler for DirectX 12. The one that is part of Windows gives up on some large shaders
//! and takes much longer for the others.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const COMPILER: &str = "dxcompiler.dll";

/// Where the compiler is, and what signs its shaders. `None` if there is only the one of Windows.
///
/// The files next to Renegade come first. Without them it is the one that Edge brings, which most computers have.
pub(crate) fn find() -> Option<[String; 2]> {
    static FOUND: LazyLock<Option<[String; 2]>> = LazyLock::new(|| {
        let edge = || installed().into_iter().find_map(|folder| newest(&folder)).map(|file| [file.clone(), file]);
        let files = beside().or_else(edge)?;
        files.iter().all(|file| keep(file)).then(|| files.map(|file| file.to_string_lossy().into_owned()))
    });
    FOUND.clone()
}

/// A number for the compiler that is used, which changes with its version.
#[cfg(windows)]
pub(crate) fn number() -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    if let Some([compiler, _]) = find() {
        let about = std::fs::metadata(compiler).ok();
        about.map(|a| (a.len(), a.modified().ok())).hash(&mut hasher);
    }
    hasher.finish()
}

/// Loads a library for good. wgpu does that for each instance and gives it back after, but this one breaks the memory of
/// the program if it goes away while another thread is still in it. Returns whether it can be loaded.
#[cfg(windows)]
fn keep(file: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut std::ffi::c_void;
    }
    let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the name ends with a zero, and starting this library has no conditions.
    unsafe { !LoadLibraryW(name.as_ptr()).is_null() }
}

#[cfg(not(windows))]
fn keep(_: &Path) -> bool {
    false
}

fn beside() -> Option<[PathBuf; 2]> {
    let program = std::env::current_exe().ok()?;
    let files = [COMPILER, "dxil.dll"].map(|name| program.with_file_name(name));
    files.iter().all(|file| file.is_file()).then_some(files)
}

/// Where Edge and its parts for other programs are. Only administrators can write there.
fn installed() -> Vec<PathBuf> {
    let programs = ["ProgramFiles(x86)", "ProgramFiles"].into_iter().filter_map(std::env::var_os);
    programs.flat_map(|p| ["Edge", "EdgeWebView"].map(|name| Path::new(&p).join("Microsoft").join(name).join("Application"))).collect()
}

/// The compiler of the newest version in a folder with one folder for each version. New ones sign shaders on their own.
fn newest(folder: &Path) -> Option<PathBuf> {
    let versions = std::fs::read_dir(folder).ok()?.flatten().filter_map(|entry| {
        let version = version(entry.file_name().to_str()?)?;
        let file = entry.path().join(COMPILER);
        file.is_file().then_some((version, file))
    });
    versions.max().map(|(_, file)| file)
}

fn version(name: &str) -> Option<[u32; 4]> {
    let parts: Vec<u32> = name.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_numbers() {
        assert_eq!(version("99.0.10.2"), Some([99, 0, 10, 2]));
        assert!(version("100.0.1.1") > version("99.9.9.9"));
        assert_eq!(version("SetupMetrics"), None);
        assert_eq!(version("1.2.3"), None);
    }

    #[test]
    fn the_newest_with_a_compiler_is_taken() {
        let folder = std::env::temp_dir().join(format!("renegade-compilers-{}", std::process::id()));
        for name in ["9.0.0.1", "10.0.0.1", "11.0.0.1", "Installer"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        for name in ["9.0.0.1", "10.0.0.1", "Installer"] {
            std::fs::write(folder.join(name).join(COMPILER), "").unwrap();
        }
        let found = newest(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, Some(folder.join("10.0.0.1").join(COMPILER)));
        assert_eq!(newest(&folder), None);
    }
}
