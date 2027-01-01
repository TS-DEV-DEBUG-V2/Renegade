// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/face.rs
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

//! The shapes and colors of figures that can be chosen, with the numbers that programs know them by.

type Color = [u8; 3];

/// Favorite colors, for the shirt.
pub const SHIRTS: [(&str, Color); 12] = [
    ("Red", [214, 48, 44]), ("Orange", [240, 128, 32]), ("Yellow", [248, 212, 48]), ("Light green", [132, 210, 52]),
    ("Green", [28, 128, 60]), ("Blue", [40, 72, 176]), ("Light blue", [72, 170, 226]), ("Pink", [240, 104, 150]),
    ("Purple", [122, 54, 166]), ("Brown", [92, 62, 34]), ("White", [232, 232, 232]), ("Black", [44, 42, 46]),
];

pub const SKINS: [(&str, Color); 6] = [
    ("Light", [252, 214, 178]), ("Warm", [246, 186, 128]), ("Tan", [216, 142, 88]), ("Rosy", [250, 184, 158]),
    ("Brown", [146, 88, 52]), ("Dark", [94, 56, 38]),
];

/// The first colors that programs know, which are for hair.
pub const HAIRS: [(&str, Color); 8] = [
    ("Black", [40, 34, 36]), ("Dark brown", [72, 42, 24]), ("Red brown", [108, 40, 22]), ("Brown", [128, 76, 34]),
    ("Grey", [136, 134, 140]), ("Olive", [96, 82, 42]), ("Light brown", [158, 110, 46]), ("Blond", [222, 182, 86]),
];

/// Those from 8 on.
pub const EYES: [(&str, Color); 6] = [
    ("Black", [32, 28, 32]), ("Grey", [108, 112, 116]), ("Brown", [108, 62, 34]), ("Olive", [106, 104, 44]),
    ("Blue", [60, 92, 176]), ("Green", [52, 124, 88]),
];

/// Those from 19 on.
pub const MOUTHS: [(&str, Color); 5] = [
    ("Orange", [210, 92, 46]), ("Red", [206, 40, 38]), ("Pink", [238, 92, 92]), ("Apricot", [240, 160, 120]), ("Dark", [110, 56, 44]),
];

/// Those from 14 on.
pub const GLASSES: [(&str, Color); 5] = [
    ("Brown", [110, 66, 26]), ("Red", [172, 30, 30]), ("Blue", [34, 52, 112]), ("Orange", [200, 104, 24]), ("Grey", [126, 120, 118]),
];

/// A color by the number that programs use. We only know names for those above.
pub fn color(number: u8) -> Color {
    let of = |list: &[(&str, Color)], first: u8| number.checked_sub(first).and_then(|i| list.get(i as usize)).map(|c| c.1);
    of(&HAIRS, 0).or(of(&EYES, 8)).or(of(&GLASSES, 14)).or(of(&MOUTHS, 19)).unwrap_or([120, 110, 116])
}

/// The color of the skin by its own numbers.
pub fn skin(number: u8) -> Color {
    SKINS[number as usize % SKINS.len()].1
}

/// The shapes that can be chosen, by the numbers that programs get.
pub const FACE: [(u8, &str); 6] = [(0, "Oval"), (1, "Round"), (2, "Long"), (3, "Wide"), (4, "Pointed"), (5, "Square")];
pub const HAIR: [(u8, &str); 12] = [
    (33, "Short"), (30, "None"), (12, "Long"), (34, "Side part"), (13, "Bob"), (35, "Spiky"), (14, "Bun"), (15, "Ponytail"),
    (36, "Curly"), (37, "Fringe"), (38, "Mohawk"), (16, "Pigtails"),
];
pub const EYE: [(u8, &str); 8] =
    [(2, "Oval"), (4, "Round"), (1, "Dots"), (0, "Happy"), (3, "Sleepy"), (5, "Lashes"), (6, "Narrow"), (7, "Closed")];
pub const BROW: [(u8, &str); 6] = [(6, "Curved"), (0, "Straight"), (1, "Thick"), (2, "Angry"), (3, "Worried"), (4, "Thin")];
pub const NOSE: [(u8, &str); 6] = [(1, "Small"), (0, "Round"), (2, "Long"), (3, "Pointed"), (4, "Wide"), (5, "Dots")];
pub const MOUTH: [(u8, &str); 8] = [
    (23, "Smile"), (0, "Straight"), (1, "Grin"), (2, "Open"), (3, "Sad"), (4, "Small"), (5, "Crooked"), (6, "Full lips"),
];
pub const BEARD: [(u8, &str); 6] = [(0, "None"), (1, "Goatee"), (2, "Chin"), (3, "Full"), (4, "Long"), (5, "Stubble")];
pub const MUSTACHE: [(u8, &str); 6] = [(0, "None"), (1, "Thick"), (2, "Thin"), (3, "Curled"), (4, "Short"), (5, "Drooping")];
pub const GLASS: [(u8, &str); 6] = [(0, "None"), (1, "Round"), (2, "Square"), (3, "Wide"), (4, "Half"), (5, "Sunglasses")];
