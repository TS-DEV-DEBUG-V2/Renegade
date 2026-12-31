// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/mods/programs.rs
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

//! Patches of programs. Each is for one build only, whose number is the name of the file or stands in it.

use std::fs;
use std::io;
use std::path::Path;

use super::{ips, pchtxt};
use crate::Module;

/// All programs that a game can have, and what describes them.
pub fn names() -> impl Iterator<Item = String> {
    let subsdks = (0..10).map(|i| format!("subsdk{i}"));
    ["main.npdm", "rtld", "main"].map(String::from).into_iter().chain(subsdks).chain(["sdk".to_string()])
}

/// Patches count from the header of the file, which is not in memory.
const HEADER: usize = 0x100;

struct Patch {
    /// The build, as text without the zeros at its end.
    build: String,
    changes: Vec<(usize, Vec<u8>)>,
}

#[derive(Default)]
pub struct Patches {
    all: Vec<Patch>,
    /// Files that could not be read, and why.
    pub wrong: Vec<String>,
}

fn short(build: &str) -> String {
    build.trim_end_matches('0').to_ascii_lowercase()
}

impl Patches {
    /// Reads all in a folder. It does not have to be there.
    pub fn read(folder: &Path) -> io::Result<Patches> {
        let mut found = Patches::default();
        if !folder.is_dir() {
            return Ok(found);
        }
        let mut files: Vec<_> = fs::read_dir(folder)?.flatten().map(|e| e.path()).collect();
        files.sort();
        for file in files {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            match file.extension().map(|e| e.to_ascii_lowercase()) {
                Some(kind) if kind == "ips" => match ips::read(&fs::read(&file)?) {
                    Some(changes) => found.all.push(Patch { build: short(&name[..name.len() - 4]), changes }),
                    None => found.wrong.push(format!("{name} is damaged")),
                },
                Some(kind) if kind == "pchtxt" => match pchtxt::read(&String::from_utf8_lossy(&fs::read(&file)?)) {
                    Ok(all) => found.all.extend(all.into_iter().map(|t| Patch { build: short(&t.build), changes: t.patches })),
                    Err(line) => found.wrong.push(format!("line {line} of {name} makes no sense")),
                },
                _ => {}
            }
        }
        Ok(found)
    }

    /// Changes a program, and returns how many changes were made and how many do not fit into it.
    pub fn apply(&self, module: &mut Module) -> (usize, usize) {
        let build: String = module.build_id.iter().map(|b| format!("{b:02x}")).collect();
        let build = short(&build);
        let (mut done, mut outside) = (0, 0);
        for (at, new) in self.all.iter().filter(|p| p.build == build).flat_map(|p| &p.changes) {
            let place = at.checked_sub(HEADER).and_then(|at| module.image.get_mut(at..at.checked_add(new.len())?));
            match place {
                Some(place) => {
                    place.copy_from_slice(new);
                    done += 1;
                }
                None => outside += 1,
            }
        }
        (done, outside)
    }
}

#[test]
fn only_the_right_build_is_changed() {
    use crate::Segment;
    let root = std::env::temp_dir().join(format!("renegade-patches-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("AB10.ips"), b"PATCH\x00\x01\x02\x00\x02hiEOF").unwrap();
    fs::write(root.join("other.pchtxt"), "@nsobid-AB1\n@enabled\n00000100 FF\n00FFFFFF 00\n@nsobid-CD\n00000100 11").unwrap();
    fs::write(root.join("bad.ips"), b"PATCH").unwrap();
    let patches = Patches::read(&root).unwrap();
    assert_eq!(patches.wrong, ["bad.ips is damaged"]);
    let part = Segment { offset: 0, size: 8 };
    let mut module = Module { image: vec![0; 8], text: part, rodata: part, data: part, build_id: [0; 32] };
    module.build_id[..2].copy_from_slice(&[0xab, 0x10]);
    assert_eq!(patches.apply(&mut module), (2, 1));
    assert_eq!(module.image, [0xff, 0, b'h', b'i', 0, 0, 0, 0]);
    module.build_id[0] = 0;
    assert_eq!(patches.apply(&mut module), (0, 0));
    fs::remove_dir_all(&root).unwrap();
}
