// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/pages.rs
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


//! Web pages that come with a game, such as its manual and its legal notices. They are in contents of their own, which
//! have to be decrypted already, like everything else.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::data::{Data, Piece};
use crate::dump;
use crate::package::{card, long, partition, word};

/// The folder in which consoles look for the pages of a program.
const DOCUMENTS: &str = "html-document";
/// Something that every content with legal notices has.
const LEGAL: &str = "legalinfo.xml";

/// The files of one content.
pub struct Pages {
    data: Data,
    /// Where each file is, and how large.
    files: HashMap<String, (u64, u64)>,
}

impl Pages {
    pub fn new(data: Data) -> io::Result<Pages> {
        let (start, files) = data.listing()?;
        let files = files.into_iter().map(|f| (f.path, (start.saturating_add(f.at), f.size))).collect();
        Ok(Pages { data, files })
    }

    pub fn has(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        const LARGEST: u64 = 1 << 30;
        let &(at, size) = self.files.get(path).filter(|f| f.1 <= LARGEST)?;
        let mut out = vec![0; size as usize];
        self.data.read(at, &mut out).ok()?;
        Some(out)
    }

    fn is_legal(&self) -> bool {
        self.has(LEGAL)
    }

    fn has_documents(&self) -> bool {
        self.files.keys().any(|f| f.starts_with(DOCUMENTS) && f[DOCUMENTS.len()..].starts_with('/'))
    }
}

/// All pages that a game has.
#[derive(Default)]
pub struct Library {
    pub manual: Option<Pages>,
    pub legal: Option<Pages>,
}

impl Library {
    fn add(&mut self, pages: Pages) {
        if pages.is_legal() {
            self.legal.get_or_insert(pages);
        } else if pages.has_documents() {
            self.manual.get_or_insert(pages);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.manual.is_none() && self.legal.is_none()
    }
}

/// The pages of a game in a file or a folder. Games run without them, so nothing here is an error.
pub fn of(game: &Path) -> Library {
    let mut library = Library::default();
    if game.is_dir() {
        for folder in around(game) {
            if let Ok(pages) = Data::folder(&folder).and_then(Pages::new) {
                library.add(pages);
            }
        }
    } else {
        inside(game, &mut library);
    }
    library
}

/// Folders with pages in the folder of a game, and next to it.
fn around(game: &Path) -> Vec<PathBuf> {
    const PARTS: [&str; 3] = ["", "0", "romfs"];
    let package = dump::package_of(game);
    let below = [Some(game), package].into_iter().flatten().flat_map(dump::folders);
    let all = [game.to_path_buf()].into_iter().chain(below);
    let parts = all.flat_map(|f| PARTS.map(|part| f.join(part)));
    parts.filter(|f| f.join(DOCUMENTS).is_dir() || f.join(LEGAL).is_file()).collect()
}

fn inside(game: &Path, library: &mut Library) {
    let Ok(whole) = Piece::open(game) else { return };
    let secure = match card(&whole) {
        Ok(Some(partitions)) => partitions.into_iter().find(|p| p.0 == "secure").map(|p| p.1),
        _ => None,
    };
    let Ok(Some(files)) = partition(&secure.unwrap_or(whole)) else { return };
    for (_, piece) in files.iter().filter(|f| f.0.ends_with(".nca")) {
        if let Some(Ok(pages)) = content(piece).map(Pages::new) {
            library.add(pages);
        }
    }
}

/// The data of a content with pages.
fn content(piece: &Piece) -> Option<Data> {
    const HEADER: u64 = 0xc00;
    const UNIT: u64 = 0x200;
    const MANUAL: u8 = 3;
    const DATA: [u8; 2] = [0, 3];
    let header = piece.bytes(0, HEADER).ok()?;
    if &header[0x200..0x204] != b"NCA3" || header[0x205] != MANUAL {
        return None;
    }
    (0..4).find_map(|i| {
        let place = 0x240 + i * 0x10;
        let (start, end) = (word(&header, place) as u64 * UNIT, word(&header, place + 4) as u64 * UNIT);
        let info = &header[0x400 + i * 0x200..][..0x200];
        if start == 0 || info[2..4] != DATA {
            return None;
        }
        let section = piece.part(start, end.checked_sub(start)?)?;
        // Behind the hashes.
        section.part(long(info, 0x90), long(info, 0x98)).map(Data::image)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_in_and_around_a_game_are_found() {
        let root = std::env::temp_dir().join(format!("renegade-pages-{}", std::process::id()));
        let game = root.join("game");
        for (file, text) in [
            ("exefs/main.npdm", "META"),
            ("manual/html-document/help.htdocs/index.html", "<p>Help"),
            ("legal/romfs/legalinfo.xml", "<x/>"),
            ("legal/romfs/ipnotices.htdocs/index.html", "<p>Notices"),
        ] {
            let file = game.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let found = of(&game);
        let manual = found.manual.unwrap();
        assert_eq!(manual.read("html-document/help.htdocs/index.html").unwrap(), b"<p>Help");
        assert!(manual.read("html-document/other.html").is_none());
        assert_eq!(found.legal.unwrap().read("ipnotices.htdocs/index.html").unwrap(), b"<p>Notices");
        assert!(of(&root.join("nothing")).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
