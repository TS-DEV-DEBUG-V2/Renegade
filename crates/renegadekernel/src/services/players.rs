// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/players.rs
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


//! The screen that asks who plays.

use super::library::u32_at;
use super::screens::Choice;
use super::users::User;

const ID: usize = 0x10;

#[derive(Clone)]
pub struct Choosing {
    pub users: Vec<User>,
    /// Those that the program does not take, for example because they already play.
    pub taken: Vec<[u8; ID]>,
    /// Whether one can go on without a user.
    pub can_skip: bool,
}

/// Reads what the program wants.
pub(super) fn read(settings: &[u8], users: &[User]) -> Choosing {
    const TAKEN: std::ops::Range<usize> = 0x08..0x88;
    const CAN_SKIP: usize = 0x91;
    let taken = settings.get(TAKEN).unwrap_or(&[]).chunks_exact(ID).map(|id| <[u8; ID]>::try_from(id).unwrap());
    Choosing {
        users: users.to_vec(),
        taken: taken.filter(|id| *id != [0; ID]).collect(),
        can_skip: settings.get(CAN_SKIP).is_some_and(|&b| b != 0),
    }
}

/// What kind of screen it is. Only the first asks for a user.
pub(super) fn is_choice(settings: &[u8]) -> bool {
    u32_at(settings, 0) == 0
}

pub(super) fn answer(choice: &Choice) -> Vec<u8> {
    const CANCELLED: u64 = 124 | 1 << 9;
    let (code, id) = match choice {
        Choice::Player(id) => (0, *id),
        Choice::Nobody => (0, [0; ID]),
        _ => (CANCELLED, [0; ID]),
    };
    let mut answer = code.to_le_bytes().to_vec();
    answer.extend_from_slice(&id);
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::users::Users;

    #[test]
    fn who_is_taken_and_who_was_chosen() {
        let mut settings = vec![0; 0xa0];
        settings[0x18..0x28].fill(7);
        settings[0x91] = 1;
        let wanted = read(&settings, Users::default().all());
        assert_eq!((wanted.taken, wanted.can_skip, wanted.users.len()), (vec![[7; 16]], true, 1));
        assert!(is_choice(&settings));
        assert_eq!(answer(&Choice::Player([9; 16]))[..9], [0, 0, 0, 0, 0, 0, 0, 0, 9]);
        assert_eq!(answer(&Choice::Closed)[..4], [0x7c, 2, 0, 0]);
    }
}
