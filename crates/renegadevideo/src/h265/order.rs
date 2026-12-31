// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/h265/order.rs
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

//! Which pictures an H.265 picture refers to. The console only knows how far away they are, and decoders want to know where
//! each is in the order of showing, so that is worked out from the first picture on.

use rusty_h265::ps::ShortTermRps;

use crate::fields::Fields;

const PLACES: usize = 16;

#[derive(Default)]
pub struct Order {
    /// Where the picture at each place is in the order.
    places: [Option<i32>; PLACES],
}

#[derive(Default, Debug, PartialEq)]
pub struct References {
    pub short_term: ShortTermRps,
    /// How far before this picture, and whether it is used.
    pub long_term: Vec<(i32, bool)>,
}

/// What the structure says about references.
struct Said {
    is_first: bool,
    current: usize,
    /// How far each place is before this picture. Those with nothing in them have any value.
    before: [i32; PLACES],
    is_long: u16,
    /// The places that this picture uses.
    used: Vec<usize>,
}

impl Said {
    fn read(fields: &Fields) -> Said {
        let count = fields.u8(0x70).min(PLACES as u8) as usize;
        Said {
            is_first: fields.u8(0xb4) != 0,
            current: fields.u8(0xb6) as usize % PLACES,
            before: std::array::from_fn(|i| fields.i16(0x94 + i * 2) as i32),
            is_long: fields.u16(0x72),
            used: (0..count).map(|i| fields.u8(0x74 + i) as usize % PLACES).collect(),
        }
    }
}

impl Order {
    /// Where the next picture is, and what it refers to.
    pub fn next(&mut self, fields: &Fields) -> (i32, References) {
        self.add(&Said::read(fields))
    }

    fn add(&mut self, said: &Said) -> (i32, References) {
        /// Far enough from everything before.
        const GAP: i32 = 256;
        if said.is_first {
            self.places = [None; PLACES];
            self.places[said.current] = Some(0);
            return (0, References::default());
        }
        self.places[said.current] = None;
        let is_long = |i: usize| said.is_long >> (15 - i) & 1 != 0;
        // Everything that it uses must agree, but far ones may be cut short.
        let by = |i: usize| self.places[i].map(|p| p + said.before[i]);
        let used = said.used.iter().filter(|&&i| !is_long(i)).chain(&said.used).find_map(|&i| by(i));
        // Without any, the most places that agree are right.
        let most = || {
            let all: Vec<i32> = (0..PLACES).filter(|&i| said.before[i] != 0).filter_map(by).collect();
            all.iter().copied().max_by_key(|&v| (all.iter().filter(|&&o| o == v).count(), v))
        };
        let after = || self.places.iter().flatten().max().map_or(0, |last| last + GAP);
        let now = used.or_else(most).unwrap_or_else(after);

        let mut references = References::default();
        for i in 0..PLACES {
            let Some(place) = self.places[i] else { continue };
            let (before, is_used) = (now - place, said.used.contains(&i));
            if !is_used && before != said.before[i] || before == 0 {
                // It is not kept any more.
                self.places[i] = None;
            } else if is_long(i) {
                references.long_term.push((before, is_used));
            } else if before > 0 {
                references.short_term.neg.push((-before, is_used));
            } else {
                references.short_term.pos.push((-before, is_used));
            }
        }
        references.short_term.neg.sort_by_key(|r| -r.0);
        references.short_term.pos.sort_by_key(|r| r.0);
        self.places[said.current] = Some(now);
        (now, references)
    }
}

#[test]
fn distances_become_places() {
    let mut order = Order::default();
    let mut before = [0; PLACES];
    let said = |current, before, is_long, used: &[usize]| Said { is_first: false, current, before, is_long, used: used.to_vec() };
    order.add(&Said { is_first: true, ..said(0, before, 0, &[]) });
    // Shown fourth, then one between both, and then one that only keeps the second.
    before[0] = 4;
    assert_eq!(order.add(&said(1, before, 0, &[0])).0, 4);
    (before[0], before[1]) = (2, -2);
    let (now, references) = order.add(&said(2, before, 0, &[0, 1]));
    assert_eq!((now, references.short_term.neg, references.short_term.pos), (2, vec![(-2, true)], vec![(2, true)]));
    (before[0], before[1], before[2]) = (0, 4, 6);
    let (now, references) = order.add(&said(3, before, 1 << 14, &[1]));
    assert_eq!((now, &references.long_term[..]), (8, &[(4, true)][..]));
    assert_eq!(references.short_term.neg, [(-6, false)]);
    assert_eq!(order.places[0], None);
}
