// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/miis/stored.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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

//! Miis in the smaller form that the system keeps them in, and the file with all of them. Programs that import and
//! export Miis use both.

use std::hash::{BuildHasher, Hasher, RandomState};

use super::{Mii, Part, LOOK, MOST, SIZE};

/// How large one is: the looks as bits, the name, its number and two checksums.
pub const STORED: usize = 0x44;
const NAME: usize = 0x1c;
/// Before this, there are only the looks and the name.
pub const ID: usize = 0x30;
const SUM: usize = 0x40;

/// A file for other consoles: a mark, room for the looks and names of all, a version, how many there are, and a signature.
pub const FILE: usize = 4 + MOST * ID + 4 + 32;
const MARK: &[u8; 4] = b"NFIF";
const VERSION: u8 = 2;
const COUNT: usize = 4 + MOST * ID + 1;

/// Where each part is: the 32-bit word, its first bit, and how many it has.
const BITS: [(Part, usize, u32, u32); 45] = {
    use Part::*;
    [
        (Hair, 0, 0, 8), (Height, 0, 8, 7), (Mole, 0, 15, 1), (Build, 0, 16, 7), (HairFlip, 0, 23, 1), (HairColor, 0, 24, 7),
        (EyeColor, 1, 0, 7), (Gender, 1, 7, 1), (BrowColor, 1, 8, 7), (MouthColor, 1, 16, 7), (BeardColor, 1, 24, 7),
        (GlassesColor, 2, 0, 7), (Eyes, 2, 8, 6), (Mouth, 2, 16, 6), (EyeY, 2, 24, 5), (GlassesSize, 2, 29, 3),
        (Brows, 3, 0, 5), (Mustache, 3, 5, 3), (Nose, 3, 8, 5), (Beard, 3, 13, 3), (NoseY, 3, 16, 5), (MouthHeight, 3, 21, 3),
        (MouthY, 3, 24, 5), (BrowHeight, 3, 29, 3),
        (MustacheY, 4, 0, 5), (EyeTurn, 4, 5, 3), (GlassesY, 4, 8, 5), (EyeHeight, 4, 13, 3), (MoleX, 4, 16, 5),
        (EyeSize, 4, 21, 3), (MoleY, 4, 24, 5),
        (Glasses, 5, 0, 5), (Color, 5, 8, 4), (Face, 5, 12, 4), (Skin, 5, 16, 4), (Wrinkles, 5, 20, 4), (Makeup, 5, 24, 4),
        (EyeX, 5, 28, 4),
        (BrowSize, 6, 0, 4), (BrowTurn, 6, 4, 4), (BrowX, 6, 8, 4), (NoseSize, 6, 16, 4), (MouthSize, 6, 20, 4),
        (MustacheSize, 6, 24, 4), (MoleSize, 6, 28, 4),
    ]
};
/// The height of eyebrows starts at 3, and is stored without that.
const BROW_Y: (usize, u32, u32, u8) = (6, 12, 4, 3);

/// The checksum that the system uses, which starts with `sum`.
fn checksum(sum: u16, data: &[u8]) -> u16 {
    data.iter().fold(sum, |sum, &byte| {
        (0..8).fold(sum ^ (byte as u16) << 8, |sum, _| if sum & 0x8000 != 0 { sum << 1 ^ 0x1021 } else { sum << 1 })
    })
}

impl Mii {
    pub(super) fn stored(&self) -> [u8; STORED] {
        let mut words = [0u32; 7];
        for (part, word, first, _) in BITS {
            words[word] |= (self.get(part) as u32) << first;
        }
        words[BROW_Y.0] |= (self.get(Part::BrowY).saturating_sub(BROW_Y.3) as u32) << BROW_Y.1;
        let mut all = [0; STORED];
        for (to, word) in all.chunks_exact_mut(4).zip(words) {
            to.copy_from_slice(&word.to_le_bytes());
        }
        all[NAME..ID].copy_from_slice(&self.bytes()[0x10..][..ID - NAME]);
        all[ID..SUM].copy_from_slice(&self.id);
        let sum = checksum(0, &all[..SUM]);
        all[SUM..SUM + 2].copy_from_slice(&sum.to_be_bytes());
        // The other one is about the console that it was made on, whose number is 0 here.
        let sum = checksum(checksum(0, &[0; 16]), &all[..SUM + 2]);
        all[SUM + 2..].copy_from_slice(&sum.to_be_bytes());
        all
    }

    /// `None` if there is none, which has no number. Looks that programs do not know become the nearest ones.
    pub(super) fn from_stored(data: &[u8]) -> Option<Mii> {
        let data = data.get(..STORED)?;
        let mut mii = Mii::numbered(&data[ID..SUM], &data[NAME..ID])?;
        let words: [u32; 7] = std::array::from_fn(|i| u32::from_le_bytes(std::array::from_fn(|b| data[i * 4 + b])));
        let get = |word: usize, first: u32, count: u32| (words[word] >> first & ((1 << count) - 1)) as u8;
        for (part, word, first, count) in BITS {
            mii.set(part, get(word, first, count));
        }
        mii.set(Part::BrowY, get(BROW_Y.0, BROW_Y.1, BROW_Y.2) + BROW_Y.3);
        Some(mii)
    }

    /// From looks and a name alone, with a new number.
    pub(super) fn from_core(data: &[u8]) -> Option<Mii> {
        let mut all = [0; STORED];
        all[..ID].copy_from_slice(data.get(..ID)?);
        all[ID..SUM].copy_from_slice(&new_id());
        Mii::from_stored(&all)
    }

    /// From what `bytes` gives.
    pub(super) fn from_bytes(data: &[u8]) -> Option<Mii> {
        let data = data.get(..SIZE)?;
        Some(Mii::numbered(&data[..16], &data[0x10..0x24])?.with(&data[LOOK..]))
    }

    fn numbered(id: &[u8], name: &[u8]) -> Option<Mii> {
        let id: [u8; 16] = id.try_into().ok().filter(|id| *id != [0; 16])?;
        let units = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0);
        let name: String = char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect();
        Some(Mii::new(id, &name))
    }
}

/// The signature stays empty: it needs a key of the console, which Renegade does not have. So consoles refuse this file.
pub fn to_file(miis: &[Mii]) -> Vec<u8> {
    let mut file = MARK.to_vec();
    miis.iter().take(MOST).for_each(|mii| file.extend_from_slice(&mii.stored()[..ID]));
    file.resize(FILE, 0);
    (file[COUNT - 1], file[COUNT]) = (VERSION, miis.len().min(MOST) as u8);
    file
}

/// `None` if this is something else. The file has no numbers, so each gets a new one, unless `old` has the same Mii. Nobody
/// can tell here whether the signature is right, so it is not looked at.
pub fn from_file(file: &[u8], old: &[Mii]) -> Option<Vec<Mii>> {
    let file = file.get(..FILE).filter(|f| f.starts_with(MARK) && f[COUNT] as usize <= MOST)?;
    let mut all: Vec<Mii> = Vec::new();
    for core in file[4..].chunks_exact(ID).take(file[COUNT] as usize) {
        let mut mii = Mii::from_core(core)?;
        let same = old.iter().find(|m| m.name == mii.name && m.look == mii.look && all.iter().all(|a| a.id != m.id));
        if let Some(same) = same {
            mii.id = same.id;
        }
        all.push(mii);
    }
    Some(all)
}

/// A number that nobody else has.
fn new_id() -> [u8; 16] {
    // Each of these starts with other random numbers.
    let random = || RandomState::new().build_hasher().finish() as u128;
    Mii::new((random() << 64 | random() | 1).to_be_bytes(), "").id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Mii> {
        (0..40u8).map(|i| {
            let look: Vec<u8> = (0..SIZE - LOOK).map(|at| (at as u8).wrapping_mul(31).wrapping_add(i * 7)).collect();
            Mii::new([i + 1; 16], &format!("Mii Ä{i}")).with(&look)
        }).collect()
    }

    #[test]
    fn nothing_gets_lost() {
        for mii in some() {
            assert_eq!(Mii::from_stored(&mii.stored()).as_ref(), Some(&mii));
            assert_eq!(Mii::from_bytes(&mii.bytes()).as_ref(), Some(&mii));
        }
        let file = to_file(&some());
        assert_eq!((file.len(), from_file(&file, &some())), (0x12e8, Some(some())));
        // Without the old ones, only the numbers are others.
        let new = from_file(&file, &[]).unwrap();
        assert!(new.iter().zip(some()).all(|(a, b)| a.id != b.id && (&a.name, &a.look) == (&b.name, &b.look)));
        assert!(new.iter().enumerate().all(|(i, a)| new[..i].iter().all(|b| a.id != b.id)));
    }

    #[test]
    fn parts_do_not_overlap() {
        let mut words = [0u32; 7];
        let brows = (Part::BrowY, BROW_Y.0, BROW_Y.1, BROW_Y.2);
        for (part, word, first, count) in BITS.into_iter().chain([brows]) {
            let mask = ((1u32 << count) - 1) << first;
            assert_eq!(words[word] & mask, 0, "{part:?}");
            words[word] |= mask;
            let more = if part == Part::BrowY { BROW_Y.3 } else { 0 };
            assert!((Mii::limits(part).2 - more) as u32 <= mask >> first, "{part:?}");
        }
    }

    #[test]
    fn broken_files_are_refused() {
        let mut file = to_file(&some());
        file[COUNT] = 101;
        assert_eq!(from_file(&file, &[]), None);
        assert_eq!(from_file(MARK, &[]), None);
        assert_eq!(Mii::from_stored(&[0; STORED]), None);
        // A known value of this checksum.
        assert_eq!(checksum(0, b"123456789"), 0x31c3);
    }
}
