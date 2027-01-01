// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/cuts.rs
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


//! How hair can be cut. Programs know 132 numbers for it. Twelve of them can be chosen in the launcher, and have the
//! form that is drawn there. The others are like one of those, each a bit different.

use super::hair::on_skull;
use super::mesh::{add, scaled, Point};
use super::vary;

/// Where hair ends, as heights above the middle of the head.
#[derive(Clone, Copy, Default)]
pub struct Line {
    pub front: f32,
    pub side: f32,
    pub back: f32,
    /// How much lower it is at the edges of the forehead than in its middle.
    pub arch: f32,
    /// How much it is combed to one side.
    pub part: f32,
    /// How deep points go that hair ends with, and how many there are.
    pub teeth: f32,
    pub count: f32,
}

pub enum Extra {
    Ball(Point, Point),
    /// From a point past one to another, with a thickness.
    Lock(Point, Point, Point, f32),
}

pub struct Cut {
    pub line: Line,
    /// How far it is from the skull.
    pub thick: f32,
    /// Whether it goes straight down and not along the neck.
    pub falls: bool,
    /// How much wider or narrower it is at its end.
    pub flare: f32,
    /// How high waves are, and how many there are around the head and down.
    pub waves: (f32, f32, f32),
    pub extras: Vec<Extra>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Short, None, Long, Side, Bob, Spiky, Bun, Tail, Curly, Fringe, Mohawk, Tails,
}
use Kind::*;

/// Those with names, and the kinds that all others have by turns.
const NAMED: [(usize, Kind); 12] = [
    (33, Short), (30, None), (12, Long), (34, Side), (13, Bob), (35, Spiky), (14, Bun), (15, Tail), (36, Curly), (37, Fringe),
    (38, Mohawk), (16, Tails),
];
const OTHERS: [Kind; 14] = [Short, Long, Side, Bob, Fringe, Spiky, Tail, Short, Curly, Long, Bun, Side, Tails, Fringe];

pub fn cut(number: usize) -> Cut {
    let named = NAMED.iter().find(|n| n.0 == number);
    let kind = named.map_or(OTHERS[number % OTHERS.len()], |n| n.1);
    // From -1 to 1, and 0 for those with names.
    let more = |what: usize| if named.is_some() { 0.0 } else { vary(number, what) * 2.0 - 1.0 };
    let line = Line { front: 15.0 + more(0) * 1.5, side: -4.0 + more(1) * 3.0, back: -19.0 + more(2) * 3.0, count: 5.0, ..Line::default() };
    let usual = Cut { line, thick: 3.0 + more(3) * 0.8, falls: false, flare: 0.0, waves: (0.0, 0.0, 0.0), extras: Vec::new() };
    match kind {
        None => Cut { thick: 0.0, ..usual },
        Short => Cut { line: Line { teeth: 2.5 + more(4) * 1.5, count: 4.0 + (more(5) * 2.0).round(), ..line }, ..usual },
        Side => Cut { line: Line { front: 17.0, part: 5.5 + more(4), ..line }, thick: 3.8, ..usual },
        Fringe => Cut { line: Line { front: 9.5 + more(0), side: -8.0 + more(1) * 3.0, teeth: 1.5 + more(4), count: 7.0, ..line }, thick: 3.6, ..usual },
        Long => {
            let back = -36.0 + more(2) * 8.0;
            let line = Line { front: 19.0, side: back + 1.0, back, arch: 11.0 + more(4) * 2.0, ..line };
            Cut { line, thick: 3.6, falls: true, flare: -0.04 + more(5) * 0.08, waves: (0.5 + more(6) * 0.5, 9.0, 9.0), ..usual }
        }
        Bob => {
            let back = -21.0 + more(2) * 4.0;
            let line = Line { front: 11.0 + more(0), side: back, back, ..line };
            Cut { line, thick: 4.2, falls: true, flare: 0.05 + more(5) * 0.08, ..usual }
        }
        Spiky => {
            let extras = (0..26).map(|i| {
                let (ring, along) = if i < 8 { (1.25, i as f32 / 8.0) } else { (0.72, (i - 8) as f32 / 18.0) };
                let (from, out) = on_skull(ring, (along - 0.5) * std::f32::consts::TAU + 0.2);
                let long = 11.0 + more(4) * 3.0 + vary(i, number) * 3.0;
                let tip = add(add(from, scaled(out, long)), [0.0, 4.0, -1.5]);
                Extra::Lock(scaled(from, 0.94), add(from, scaled(out, long * 0.5)), tip, 7.0)
            });
            Cut { line: Line { teeth: 4.0, count: 5.0, front: 17.0, ..line }, extras: extras.collect(), ..usual }
        }
        Curly => {
            let extras = (0..46).map(|i| {
                // Evenly over the part of the head above the line.
                let along = (i as f32 + 0.5) / 46.0;
                let around = i as f32 * 2.399_963;
                let is_front = around.cos() > 0.45;
                let up = (1.0 - along * if is_front { 0.5 } else { 1.25 }).clamp(-1.0, 1.0).asin();
                let size = 7.4 + more(4) + vary(i, 3);
                Extra::Ball(scaled(on_skull(up, around).0, 1.03), [size; 3])
            });
            Cut { line: Line { front: 17.0, ..line }, extras: extras.collect(), ..usual }
        }
        Bun => {
            let (high, size) = (34.0 + more(4) * 3.0, 9.5 + more(5) * 1.5);
            let ball = Extra::Ball([0.0, high, -7.0], [size * 1.1, size, size * 1.1]);
            Cut { line: Line { front: 19.0, arch: 9.0, ..line }, thick: 2.2, extras: vec![ball], ..usual }
        }
        Tail => {
            let low = -18.0 + more(4) * 10.0;
            let tail = Extra::Lock([0.0, 15.0, -24.0], [0.0, 24.0 + more(5) * 4.0, -52.0], [0.0, low, -40.0], 9.5);
            let band = Extra::Ball([0.0, 15.5, -27.0], [5.0; 3]);
            Cut { line: Line { front: 19.0, arch: 9.0, ..line }, thick: 2.2, extras: vec![tail, band], ..usual }
        }
        Tails => {
            let low = -26.0 + more(4) * 8.0;
            let side = |s: f32| [
                Extra::Lock([s * 27.0, 6.0, -6.0], [s * 52.0, 8.0, -8.0], [s * 40.0, low, -4.0], 8.5),
                Extra::Ball([s * 31.0, 6.0, -6.5], [4.6; 3]),
            ];
            let extras = side(-1.0).into_iter().chain(side(1.0)).collect();
            Cut { line: Line { front: 18.0, arch: 8.0, ..line }, thick: 2.4, extras, ..usual }
        }
        Mohawk => {
            let extras = (0..9).map(|i| {
                let over = 0.55 + i as f32 * 0.25;
                let (up, around) = if over < std::f32::consts::FRAC_PI_2 { (over, 0.0) } else { (std::f32::consts::PI - over, std::f32::consts::PI) };
                let (from, out) = on_skull(up, around);
                Extra::Lock(scaled(from, 0.9), add(from, scaled(out, 8.0)), add(from, scaled(out, 17.0)), 7.5)
            });
            Cut { thick: 0.0, extras: extras.collect(), ..usual }
        }
    }
}
