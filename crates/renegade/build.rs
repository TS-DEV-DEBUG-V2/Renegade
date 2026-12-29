// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/build.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! Gives the program on Windows its icon, and the details that the Explorer shows.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "src/ui/mark.rs"]
mod mark;

fn main() {
    for file in ["build.rs", "src/ui/mark.rs"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let set = |name: &str| env::var(name).unwrap_or_default();
    if set("CARGO_CFG_TARGET_OS") != "windows" {
        return;
    }
    let folder = PathBuf::from(set("OUT_DIR"));
    fs::write(folder.join("renegade.ico"), icon()).expect("the build folder can be written");
    fs::write(folder.join("renegade.rc"), details(&set("CARGO_PKG_VERSION"))).expect("the build folder can be written");
    // Programs work without an icon, so nobody has to install a tool for it.
    match compile(&folder, set("CARGO_CFG_TARGET_ENV") == "msvc") {
        Some(file) => println!("cargo:rustc-link-arg-bins={}", file.display()),
        None => println!("cargo:warning=No windres or rc was found, so the program has no icon"),
    }
}

/// Every size that Windows asks for, as an .ico file.
fn icon() -> Vec<u8> {
    const SIZES: [usize; 7] = [16, 24, 32, 48, 64, 128, 256];
    const ENTRY: usize = 16;
    let mut file = [0u16, 1, SIZES.len() as u16].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let mut pictures = Vec::new();
    let start = file.len() + SIZES.len() * ENTRY;
    for side in SIZES {
        let at = start + pictures.len();
        // The mask after the pixels stays empty, as they know themselves how solid they are.
        let mask = side.div_ceil(32) * 4 * side;
        let size = 40 + side * side * 4 + mask;
        let short = |v: usize| (v as u16).to_le_bytes();
        let long = |v: usize| (v as u32).to_le_bytes();
        // 0 stands for 256.
        file.extend([side as u8, side as u8, 0, 0]);
        file.extend([short(1), short(32)].concat());
        file.extend([long(size), long(at)].concat());
        pictures.extend([long(40), long(side), long(side * 2)].concat());
        pictures.extend([short(1), short(32)].concat());
        pictures.extend([long(0), long(0), long(0), long(0), long(0), long(0)].concat());
        // From the bottom row to the top one, with blue first.
        for row in mark::draw(side, &[mark::BLADE, mark::BOLT]).chunks_exact(side * 4).rev() {
            pictures.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        }
        pictures.resize(pictures.len() + mask, 0);
    }
    file.extend(pictures);
    file
}

fn details(version: &str) -> String {
    let numbers = version.split(['.', '-']).take(3).collect::<Vec<_>>().join(",");
    format!(
        r#"1 ICON "renegade.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "ProductName", "Renegade"
      VALUE "FileDescription", "Renegade"
      VALUE "CompanyName", "TS-DEV-DEBUG-V2"
      VALUE "LegalCopyright", "(C) 2026 TS-DEV-DEBUG-V2, AGPL-3.0"
      VALUE "OriginalFilename", "renegade.exe"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn compile(folder: &Path, msvc: bool) -> Option<PathBuf> {
    let (tools, arguments, out): (&[&str], &[&str], _) = if msvc {
        (&["rc", "llvm-rc"], &["/nologo", "/fo", "renegade.res", "renegade.rc"], "renegade.res")
    } else {
        // The last one is where TDM-GCC puts itself, which is not always in the path.
        (
            &["windres", "x86_64-w64-mingw32-windres", "C:/TDM-GCC-64/bin/windres.exe"],
            &["renegade.rc", "-O", "coff", "-o", "renegade.o"],
            "renegade.o",
        )
    };
    let works = |tool: &&&str| {
        let mut command = Command::new(tool);
        if let Some(beside) = Path::new(tool).parent().filter(|p| p.is_absolute()) {
            // It starts the C preprocessor from there.
            let path = env::var_os("PATH").unwrap_or_default();
            let all = [beside.to_path_buf()].into_iter().chain(env::split_paths(&path));
            command.env("PATH", env::join_paths(all).expect("these came from a path"));
        }
        command.args(arguments).current_dir(folder).status().is_ok_and(|s| s.success())
    };
    tools.iter().find(works).map(|_| folder.join(out))
}
