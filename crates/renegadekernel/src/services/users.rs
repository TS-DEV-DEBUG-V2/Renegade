// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/users.rs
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

//! Who can play. The frontend decides that, and programs see the names, the pictures and which one is playing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The one that is always there. Any number but zero, which means nobody.
pub const FIRST: [u8; 16] = *b"Renegade user 01";
/// As many as the console has room for.
pub const MOST: usize = 8;
/// Bytes of a name, with a zero at the end.
const NAME_SIZE: usize = 0x20;

#[derive(Clone, Debug)]
pub struct User {
    /// Must not be zero.
    pub id: [u8; 16],
    pub name: String,
    /// A JPEG of 256x256, or nothing.
    pub picture: Arc<[u8]>,
}

impl User {
    /// The name as programs get it, cut where a letter ends.
    pub fn name_bytes(&self) -> [u8; NAME_SIZE] {
        let mut end = self.name.len().min(NAME_SIZE - 1);
        while !self.name.is_char_boundary(end) {
            end -= 1;
        }
        let mut bytes = [0; NAME_SIZE];
        bytes[..end].copy_from_slice(&self.name.as_bytes()[..end]);
        bytes
    }
}

/// Never empty. The first one is playing.
pub struct Users(Vec<User>);

impl Default for Users {
    fn default() -> Users {
        Users(vec![User { id: FIRST, name: "Renegade".into(), picture: Arc::new([]) }])
    }
}

impl Users {
    pub fn new(users: Vec<User>) -> Users {
        let users: Vec<_> = users.into_iter().filter(|u| u.id != [0; 16]).take(MOST).collect();
        if users.is_empty() { Users::default() } else { Users(users) }
    }

    pub fn playing(&self) -> &User {
        &self.0[0]
    }

    pub fn all(&self) -> &[User] {
        &self.0
    }

    pub fn find(&self, id: Option<&[u8]>) -> Option<&User> {
        self.0.iter().find(|u| Some(&u.id[..]) == id)
    }

    /// Where the saves of a user are, if those of the first one are in `folder`. Programs that do not say whose they want
    /// get those of who is playing.
    pub fn saves(&self, folder: &Path, id: Option<&[u8]>) -> PathBuf {
        let user = self.find(id).unwrap_or(self.playing());
        if user.id == FIRST {
            return folder.to_owned();
        }
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let id: String = user.id.iter().map(|b| format!("{b:02x}")).collect();
        folder.with_file_name(format!("{name} user {id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: u8, name: &str) -> User {
        User { id: [id; 16], name: name.into(), picture: Arc::new([]) }
    }

    #[test]
    fn there_is_always_someone() {
        assert_eq!(Users::new(Vec::new()).playing().name, "Renegade");
        assert_eq!(Users::new(vec![user(0, "nobody")]).playing().id, FIRST);
        assert_eq!(Users::new((1..20).map(|i| user(i, "x")).collect()).all().len(), MOST);
    }

    #[test]
    fn everyone_has_their_own_saves() {
        let users = Users::new(vec![user(7, "Seven"), Users::default().playing().clone()]);
        let folder = Path::new("saves").join("0100");
        assert_eq!(users.saves(&folder, Some(&FIRST)), folder);
        let seven = users.saves(&folder, Some(&[7; 16]));
        assert_eq!(seven, Path::new("saves").join("0100 user 07070707070707070707070707070707"));
        // Nobody in particular.
        assert_eq!(users.saves(&folder, Some(&[0; 16])), seven);
    }

    #[test]
    fn long_names_end_with_a_whole_letter() {
        let name = user(1, "ääääääääääääääääääää").name_bytes();
        assert_eq!((name[29], name[30], name[31]), (0xa4, 0, 0));
    }
}
