// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/data/merged.rs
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

//! Data of a game with some files replaced or added, without writing any of it: the old files stay where they are, the new
//! ones follow, and only the tables are made again.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use super::{Content, Data, Table, DATA_START, NOTHING};

/// A file of a mod: its place in the game, the file on the host, and its size.
pub type New = (String, PathBuf, u64);

#[derive(Default)]
struct Folder {
    folders: BTreeMap<String, Folder>,
    /// Where each file starts, and its size.
    files: BTreeMap<String, (u64, u64)>,
}

impl Folder {
    /// `false` if a file has the name of a folder, or the other way around.
    fn put(&mut self, path: &str, place: (u64, u64)) -> bool {
        let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let Some(name) = parts.pop() else { return false };
        let mut folder = self;
        for part in parts {
            if folder.files.contains_key(part) {
                return false;
            }
            folder = folder.folders.entry(part.to_string()).or_default();
        }
        let is_free = !folder.folders.contains_key(name);
        if is_free {
            folder.files.insert(name.to_string(), place);
        }
        is_free
    }

    fn count(&self) -> (usize, usize) {
        self.folders.values().map(Folder::count).fold((1, self.files.len()), |a, b| (a.0 + b.0, a.1 + b.1))
    }

    /// Adds everything below to the tables, and returns the entry of this one.
    fn add(&self, parent: Option<u32>, name: &str, folders: &mut Table, files: &mut Table) -> u32 {
        const SIBLING: usize = 1;
        const FIRST_FOLDER: usize = 2;
        const FIRST_FILE: usize = 3;
        let place = folders.add(parent.unwrap_or(0), &[NOTHING; 3], name);
        let mut last = None;
        for (name, &(at, size)) in &self.files {
            let file = files.add(place, &[NOTHING, at as u32, (at >> 32) as u32, size as u32, (size >> 32) as u32], name);
            match last.replace(file) {
                Some(last) => files.set(last, SIBLING, file),
                None => folders.set(place, FIRST_FILE, file),
            }
        }
        let mut last = None;
        for (name, folder) in &self.folders {
            let inner = folder.add(Some(place), name, folders, files);
            match last.replace(inner) {
                Some(last) => folders.set(last, SIBLING, inner),
                None => folders.set(place, FIRST_FOLDER, inner),
            }
        }
        place
    }
}

impl Data {
    /// The same data with these files in it, of which later ones win. Also tells which could not be added.
    pub fn with(self, new: Vec<New>) -> io::Result<(Data, Vec<String>)> {
        let (start, old) = self.listing()?;
        let mut root = Folder::default();
        for file in old {
            root.put(&file.path, (file.at, file.size));
        }
        let behind = self.size.checked_sub(start).ok_or(io::ErrorKind::InvalidData)?;
        let mut parts = vec![(DATA_START, behind, Content::Data(Arc::new(self), start))];
        let (mut end, mut left_out) = (behind, Vec::new());
        for (path, file, size) in new {
            end = end.next_multiple_of(16);
            if !root.put(&path, (end, size)) {
                left_out.push(path);
                continue;
            }
            if size != 0 {
                parts.push((DATA_START + end, size, Content::File(file)));
            }
            end += size;
        }
        let count = root.count();
        let (mut folders, mut files) = (Table::new(count.0), Table::new(count.1));
        root.add(None, "", &mut folders, &mut files);
        Ok((Data::finished(folders, files, parts, end), left_out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_replace_and_add_files() {
        let root = std::env::temp_dir().join(format!("renegade-merged-{}", std::process::id()));
        for folder in ["game/a/deep", "game/b", "mod"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        for (name, text) in [("a/one", "old one"), ("a/deep/two", "old two"), ("b/three", "old three"), ("top", "old top")] {
            write(&format!("game/{name}"), text);
        }
        let new = |place: &str, text: &str| {
            let name = format!("mod/{}", place.replace('/', "-"));
            write(&name, text);
            (place.to_string(), root.join(name), text.len() as u64)
        };
        let all = vec![new("a/one", "a new and longer one"), new("c/d/four", "new four"), new("top/five", "in a file"), new("a/deep", "x")];
        let (data, left_out) = Data::folder(&root.join("game")).unwrap().with(all).unwrap();
        assert_eq!(left_out, ["top/five", "a/deep"]);
        let (start, mut found) = data.listing().unwrap();
        found.sort_by(|a, b| a.path.cmp(&b.path));
        let read = |at: u64, size: u64| {
            let mut out = vec![0; size as usize];
            data.read(start + at, &mut out).unwrap();
            String::from_utf8(out).unwrap()
        };
        let found: Vec<_> = found.iter().map(|f| (f.path.as_str(), read(f.at, f.size))).collect();
        let wanted = [
            ("a/deep/two", "old two"),
            ("a/one", "a new and longer one"),
            ("b/three", "old three"),
            ("c/d/four", "new four"),
            ("top", "old top"),
        ];
        assert!(found.iter().map(|(n, t)| (*n, t.as_str())).eq(wanted), "{found:?}");
        drop(data);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
