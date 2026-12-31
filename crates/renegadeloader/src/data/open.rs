// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadeloader/src/data/open.rs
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

//! Files that stay open while a game reads them. Opening one takes longer than most reads, above all on Windows, where
//! every scanner looks at it again. Games can have more files than the host lets anyone keep open, so only some do.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

const MOST: usize = 64;

/// The ones that were used last are at the end.
#[derive(Default)]
pub struct Open(Mutex<Vec<(PathBuf, Arc<File>)>>);

impl Open {
    pub fn get(&self, path: &Path) -> io::Result<Arc<File>> {
        let lock = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        {
            let mut files = lock();
            if let Some(i) = files.iter().rposition(|f| f.0 == path) {
                files[i..].rotate_left(1);
                return Ok(files[files.len() - 1].1.clone());
            }
        }
        // Others can go on reading meanwhile.
        let file = Arc::new(File::open(path)?);
        let mut files = lock();
        if files.len() >= MOST {
            files.remove(0);
        }
        files.push((path.to_owned(), file.clone()));
        Ok(file)
    }
}

/// Fills `out`, or fails if there is less. Several threads can do this at once.
pub fn read_exact_at(file: &File, mut at: u64, mut out: &mut [u8]) -> io::Result<()> {
    while !out.is_empty() {
        #[cfg(windows)]
        let read = std::os::windows::fs::FileExt::seek_read(file, out, at);
        #[cfg(unix)]
        let read = std::os::unix::fs::FileExt::read_at(file, out, at);
        match read {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => {
                at += count as u64;
                out = &mut out[count..];
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[test]
fn only_some_stay_open() {
    let folder = std::env::temp_dir().join(format!("renegade open {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let open = Open::default();
    for i in 0..MOST + 6 {
        let path = folder.join(i.to_string());
        std::fs::write(&path, format!("number {i}")).unwrap();
        let mut out = vec![0; i.to_string().len()];
        read_exact_at(&open.get(&path).unwrap(), 7, &mut out).unwrap();
        assert_eq!(out, i.to_string().as_bytes());
        // Whatever is used again and again never has to go.
        open.get(&folder.join("0")).unwrap();
    }
    let files = open.0.lock().unwrap();
    assert!(files.len() == MOST && files.iter().any(|f| f.0.ends_with("0")) && !files.iter().any(|f| f.0.ends_with("1")));
    assert!(read_exact_at(&files[0].1, 0, &mut [0; 100]).is_err());
    drop(files);
    drop(open);
    std::fs::remove_dir_all(folder).unwrap();
}
