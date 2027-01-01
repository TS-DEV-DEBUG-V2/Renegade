// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/packed.rs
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


//! The two files with all parts. Each starts with a list of them, and every part is packed on its own.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;

use super::face::Use;
use super::mesh::{Mesh, Point};
use super::picture::Picture;
use super::{cuts, eyes, face, hair, lines, mouths, side_by_side, things, Detail};

pub const HAIRS: usize = 132;
pub const FACES: usize = 12;

const VERSION: u32 = 1;

struct File {
    start: Vec<u8>,
    parts: Vec<u8>,
    size_of_start: usize,
    /// The most room that a part of each kind needs.
    most: Vec<u32>,
}

impl File {
    fn new(size_of_start: usize, kinds: usize) -> File {
        File { start: Vec::new(), parts: Vec::new(), size_of_start, most: vec![0; kinds] }
    }

    fn words(&mut self, all: &[u32]) {
        all.iter().for_each(|v| self.start.extend_from_slice(&v.to_le_bytes()));
    }

    fn points(&mut self, all: &[Point]) {
        all.iter().flatten().for_each(|v| self.start.extend_from_slice(&v.to_le_bytes()));
    }

    /// Where a part is, its size, and its size in the file. With no size, there is none.
    fn part(&mut self, kind: usize, data: &[u8], packed: &[u8]) {
        if data.is_empty() {
            return self.words(&[0; 4]);
        }
        self.parts.resize(self.parts.len().next_multiple_of(16), 0);
        let at = self.size_of_start + self.parts.len();
        self.most[kind] = self.most[kind].max(data.len() as u32);
        self.words(&[at as u32, data.len() as u32, packed.len() as u32, 0]);
        self.parts.extend_from_slice(packed);
    }

    fn finish(self, name: &[u8; 4], aligned: u32) -> Vec<u8> {
        let size = self.size_of_start + self.parts.len();
        let first = [VERSION, size as u32].into_iter().chain(self.most.iter().copied()).chain(self.most.iter().map(|_| aligned));
        let mut out = name.to_vec();
        first.for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        out.extend(self.start);
        assert_eq!(out.len(), self.size_of_start, "games know where each part is listed");
        out.extend(self.parts);
        out
    }
}

fn pack(data: &[u8]) -> Vec<u8> {
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
    packed.write_all(data).and_then(|()| packed.finish()).expect("there is room")
}

pub fn shapes(detail: Detail) -> Vec<u8> {
    const SIZE_OF_START: usize = 0x14dd4;
    let mut file = File::new(SIZE_OF_START, 12);
    let mut add = |kind: usize, count: usize, make: &(dyn Fn(usize) -> Mesh + Sync)| {
        // Masks and glasses have pictures on them, and heads have wrinkles and beards.
        let (has_uv, is_hair) = (matches!(kind, 1 | 2 | 9 | 11), matches!(kind, 7 | 8));
        let made = side_by_side(count, |i| {
            let mesh = make(i);
            (!mesh.triangles.is_empty()).then(|| {
                let (data, places) = mesh.bytes(has_uv, is_hair);
                (pack(&data), data, places, mesh.bounds())
            })
        });
        for part in made {
            let Some((packed, data, places, bounds)) = part else {
                file.part(kind, &[], &[]);
                file.words(&[0; 18]);
                continue;
            };
            file.part(kind, &data, &packed);
            file.words(&std::array::from_fn::<_, 5, _>(|i| places[i].0));
            file.words(&std::array::from_fn::<_, 5, _>(|i| places[i].1));
            file.words(&[places[5].0, places[5].1]);
            file.points(&bounds);
        }
    };
    add(0, 4, &|i| things::beard(i, detail));
    add(1, FACES, &|i| face::head(i, detail));
    add(2, FACES, &|i| face::mask(i, detail));
    // Hats and foreheads that belong to hair. Our heads have a forehead already.
    (3..7).for_each(|kind| add(kind, HAIRS, &|_| Mesh::default()));
    add(7, HAIRS, &|i| hair::hair(&cuts::cut(i), Use::Free, detail));
    add(8, HAIRS, &|i| hair::hair(&cuts::cut(i), Use::UnderHat, detail));
    add(9, 1, &|_| things::glasses(detail));
    add(10, 18, &|i| things::nose(i, detail));
    add(11, 18, &|_| Mesh::default());
    (0..HAIRS).for_each(|_| file.points(&face::HAT_PLACES));
    (0..FACES).for_each(|i| file.points(&face::places(i)));
    file.finish(b"NFSR", 0x100)
}

pub fn pictures(detail: Detail, is_srgb: bool) -> Vec<u8> {
    const SIZE_OF_START: usize = 0x2428;
    let mut file = File::new(SIZE_OF_START, 11);
    let side = if detail == Detail::Low { 64 } else { 128 };
    let mut add = |kind: usize, count: usize, draw: &(dyn Fn(usize) -> Option<Picture> + Sync)| {
        let made = side_by_side(count, |i| draw(i).map(|picture| {
            let data = picture.blocks();
            (pack(&data), data, picture)
        }));
        for part in made {
            let Some((packed, data, picture)) = part else {
                file.part(kind, &[], &[]);
                file.words(&[0; 3]);
                continue;
            };
            file.part(kind, &data, &packed);
            let (format, levels) = (picture.format(), 1);
            file.words(&[0x200, picture.side as u32 * 0x1_0001, format | levels << 8]);
        }
    };
    // Games take the pictures of hats and of lines at the nose without asking whether there are any, and stop when one
    // is missing. So there always is one, with nothing on it.
    let nothing = |_| Some(Picture::shade(64, |_, _| 0.0));
    add(0, HAIRS, &nothing);
    add(1, 62, &|i| Some(eyes::eye(i, side)));
    add(2, 24, &|i| Some(lines::brow(i, side)));
    add(3, 2, &|i| Some(lines::stubble(i, side)));
    add(4, 12, &|i| lines::wrinkles(i, side));
    add(5, 12, &|i| lines::makeup(i, side, is_srgb));
    add(6, 20, &|i| lines::glasses(i, side));
    add(7, 2, &|i| lines::mole(i, side));
    add(8, 37, &|i| Some(mouths::mouth(i, side)));
    add(9, 6, &|i| lines::mustache(i, side));
    add(10, 18, &nothing);
    file.finish(b"NFTR", 0x200)
}

#[test]
fn files_are_as_games_read_them() {
    use std::io::Read;
    let word = |file: &[u8], at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    // The places that games have in their code: of beards, heads, masks, hair, glasses and noses.
    let file = shapes(Detail::Mid);
    for (at, count, size) in [(0x6c, 4, 0x58), (0x1cc, 12, 0x58), (0x5ec, 12, 0x58), (0xbf8c, 132, 0x58), (0xecec, 132, 0x58), (0x11a4c, 1, 0x58), (0x11aa4, 18, 0x58)] {
        for at in (0..count).map(|i| at + i * size) {
            if word(&file, at + 4) == 0 {
                continue;
            }
            let packed = &file[word(&file, at)..][..word(&file, at + 8)];
            let mut data = Vec::new();
            flate2::read::ZlibDecoder::new(packed).read_to_end(&mut data).unwrap();
            assert_eq!(data.len(), word(&file, at + 4));
            let corners = word(&file, at + 0x24) / 8;
            let (first, size) = (word(&file, at + 0x38), word(&file, at + 0x3c));
            assert!(corners > 0 && size > 0 && size % 6 == 0);
            assert!(data[first..first + size].chunks(2).all(|i| (u16::from_le_bytes([i[0], i[1]]) as usize) < corners));
        }
    }
    let file = pictures(Detail::Low, true);
    for (at, count) in [(0x64, 132), (0x2230, 18), (0xed4, 62), (0x159c, 24), (0x1874 + 28, 11), (0x1d7c, 37)] {
        assert!((0..count).all(|i| word(&file, at + i * 28 + 4) > 0 && word(&file, at + i * 28 + 20) == 64 * 0x1_0001));
    }
}
