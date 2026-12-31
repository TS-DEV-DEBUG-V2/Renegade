// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/library.rs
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

//! Finding programs in the folders that were chosen.

use std::fs;
use std::path::{Path, PathBuf};

use renegadeloader::package::{self, PackageError};
use renegadeloader::{addon, dump, update};
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

/// A decoded picture.
#[derive(Clone)]
pub struct Cover {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct Program {
    pub path: PathBuf,
    pub name: String,
    pub author: String,
    pub version: String,
    pub kind: &'static str,
    pub size: u64,
    pub cover: Option<Cover>,
    /// Why it cannot run.
    pub problem: Option<String>,
}

/// All programs in the folders, by name.
pub fn scan(folders: &[PathBuf]) -> Vec<Program> {
    let mut found = Vec::new();
    folders.iter().for_each(|folder| visit(folder, 0, &mut found));
    found.sort_by_key(|p| (p.name.to_lowercase(), p.path.clone()));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

fn visit(folder: &Path, depth: usize, found: &mut Vec<Program>) {
    const DEEPEST: usize = 5;
    if update::is_update(folder) || addon::is_add_on(folder) {
        return;
    }
    if package::is_game_folder(folder) {
        found.push(unpacked(folder));
        return;
    }
    // Folders that cannot be read have nothing to show.
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        // This does not follow links, which could go around in circles.
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() && depth < DEEPEST {
            visit(&path, depth + 1, found);
        } else if kind.is_file() {
            if update::is_update(&path) || addon::is_add_on(&path) {
                continue;
            }
            let size = entry.metadata().map_or(0, |m| m.len());
            found.extend(file(&path, size));
        }
    }
}

/// A game in a folder. Parts of a whole package that are chosen on their own stand for all of it.
fn unpacked(folder: &Path) -> Program {
    let folder = dump::package_of(folder).unwrap_or(folder);
    let mut program = describe(folder, "Game", 0, None);
    let Some(shown) = dump::shown(folder) else { return program };
    if let Some(title) = shown.title {
        (program.name, program.author, program.version) = (title.name, title.author, title.version);
    }
    program.cover = program.cover.or_else(|| decode(&shown.icon?));
    program
}

fn file(path: &Path, size: u64) -> Option<Program> {
    let kind = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "nro" => return homebrew(path, size),
        "nsp" => "NSP",
        "xci" => "XCI",
        "nca" => "NCA",
        _ => return None,
    };
    let problem = package::open(path).err().map(|error| match error {
        PackageError::Encrypted => "Still encrypted. Renegade only opens games that are already decrypted.".into(),
        error => error.to_string(),
    });
    Some(describe(path, kind, size, problem))
}

fn homebrew(path: &Path, size: u64) -> Option<Program> {
    let bytes = fs::read(path).ok()?;
    let mut program = describe(path, "Homebrew", size, None);
    if let Some(title) = renegadeloader::title(&bytes) {
        (program.name, program.author, program.version) = (title.name, title.author, title.version);
    }
    program.cover = renegadeloader::icon(&bytes).and_then(decode);
    Some(program)
}

/// The number of a game's program. Homebrew has none.
pub fn id_of(path: &Path) -> Option<u64> {
    let game = if path.is_dir() {
        package::open_folder(path)
    } else {
        // Only packages can be opened like this, and other files say so.
        package::open(path)
    };
    let game = game.ok()?;
    let npdm = &game.programs.iter().find(|p| p.0 == "main.npdm")?.1;
    renegadeloader::npdm(&npdm.bytes(0, npdm.size()).ok()?).ok().map(|n| n.program_id)
}

/// The name that a file or folder gives a program that does not tell its own.
pub fn name_of(path: &Path) -> String {
    let name = if path.is_dir() { path.file_name() } else { path.file_stem() };
    let mut name = name.unwrap_or_default().to_string_lossy().into_owned();
    // Files often are all in small letters, and names are not.
    if !name.contains(char::is_uppercase) {
        if let Some(first) = name.get_mut(..1) {
            first.make_ascii_uppercase();
        }
    }
    name
}

/// The name that a game in a folder tells itself, or else the one of its file or folder.
pub fn shown_name(path: &Path) -> String {
    let told = if path.is_dir() { dump::shown(path) } else { None };
    told.and_then(|s| s.title).map_or_else(|| name_of(path), |t| t.name)
}

fn describe(path: &Path, kind: &'static str, size: u64, problem: Option<String>) -> Program {
    Program {
        path: path.to_path_buf(),
        name: name_of(path),
        author: String::new(),
        version: String::new(),
        kind,
        size,
        cover: chosen_cover(path),
        problem,
    }
}

/// A picture as RGBA.
fn decode(jpeg: &[u8]) -> Option<Cover> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(jpeg, options);
    let rgba = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    (rgba.len() == width * height * 4).then_some(Cover { width, height, rgba })
}

/// A picture that someone put next to or into a game, whose own one is in a part that dumps rarely have.
fn chosen_cover(path: &Path) -> Option<Cover> {
    let beside = path.with_extension("jpg");
    let inside = ["cover.jpg", "icon.jpg"].map(|name| path.join(name));
    let file = inside.into_iter().chain([beside]).find(|f| f.is_file())?;
    decode(&fs::read(file).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_and_their_problems() {
        let root = std::env::temp_dir().join(format!("renegade-library-{}", std::process::id()));
        fs::create_dir_all(root.join("a/game/exefs")).unwrap();
        fs::write(root.join("a/game/exefs/main.npdm"), b"META").unwrap();
        fs::write(root.join("locked.nca"), vec![0x5a; 0x1000]).unwrap();
        fs::write(root.join("notes.txt"), b"nothing").unwrap();
        let found = scan(&[root.clone(), root.join("a")]);
        let short: Vec<_> = found.iter().map(|p| (p.name.as_str(), p.kind, p.problem.is_some())).collect();
        assert_eq!(short, [("Game", "Game", false), ("Locked", "NCA", true)]);
        fs::remove_dir_all(&root).unwrap();
    }
}
