// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/controllers.rs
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


//! The screen on which controllers are given to players.

use super::screens::Choice;

/// How many players the program wants.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Wanted {
    pub least: u8,
    pub most: u8,
    /// Whether one player with the console in their hands is fine.
    pub takes_handheld: bool,
    /// What the program says to each player.
    pub texts: Vec<String>,
    /// Another of these screens, such as the one for updating controllers, where nothing can be chosen.
    pub is_other: bool,
}

/// `private` says which screen it is, and `settings` what is on it.
pub(super) fn read(private: &[u8], settings: &[u8]) -> Wanted {
    const SUPPORT: u8 = 0;
    const KIND: usize = 0x0a;
    const HEADER: usize = 0x07;
    const COLORS: usize = 4;
    const TEXT: usize = 0x81;
    let is_other = private.get(KIND).is_some_and(|&kind| kind != SUPPORT);
    let byte = |at: usize| settings.get(at).copied().unwrap_or(0);
    // Newer versions have room for eight players, and older ones for four.
    let players = if settings.len() >= HEADER + 8 * (COLORS + TEXT) { 8 } else { 4 };
    let has_texts = byte(HEADER + players * COLORS) != 0;
    let text = |i: usize| {
        let at = HEADER + players * COLORS + 1 + i * TEXT;
        let bytes = settings.get(at..at + TEXT).unwrap_or(&[]);
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    };
    Wanted {
        least: byte(0).min(8),
        most: byte(1).clamp(1, 8),
        takes_handheld: byte(5) != 0 || settings.is_empty(),
        texts: if has_texts { (0..players).map(text).collect() } else { Vec::new() },
        is_other,
    }
}

pub(super) fn answer(wanted: &Wanted, choice: &Choice) -> Vec<u8> {
    /// One player, with the console in their hands.
    const HANDHELD: u32 = 0x20;
    const PLAYERS: u32 = 1;
    const CANCELLED: u32 = 3;
    // Somebody who goes back where a player is needed gets told so.
    let code = if *choice == Choice::Closed && !wanted.is_other { CANCELLED } else { 0 };
    [PLAYERS, HANDHELD, code].iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_and_what_they_are_told() {
        let mut settings = vec![0; 0x430];
        (settings[0], settings[1], settings[5]) = (1, 2, 1);
        settings[0x27] = 1;
        settings[0x28..0x2b].copy_from_slice(b"Cap");
        let wanted = read(&[0; 0x14], &settings);
        assert_eq!((wanted.least, wanted.most, wanted.takes_handheld, wanted.is_other), (1, 2, true, false));
        assert_eq!((&wanted.texts[0][..], &wanted.texts[1][..]), ("Cap", ""));
        assert_eq!(answer(&wanted, &Choice::Fine), [1, 0, 0, 0, 0x20, 0, 0, 0, 0, 0, 0, 0]);
    }
}
