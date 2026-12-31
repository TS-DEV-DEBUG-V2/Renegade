// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/quiet.rs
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

//! Instructions that a host mostly takes care of by itself: caches, special ways to divide, and what happens when threads
//! of a group part.

use super::{bits, modified, Translator};

impl Translator<'_> {
    /// `None` if it is not one of these.
    pub(super) fn quiet_operation(&mut self, w: u64, top: u32) -> Option<()> {
        match top {
            // Whether a division needs care with very large or small numbers. Programs then call a function for it, and use
            // a reciprocal otherwise. The host's own numbers are good enough for that, unless there is nothing to divide by.
            0x5c88..=0x5c8f | 0x4c88..=0x4c8f | 0x3888..=0x388f | 0x3988..=0x398f => {
                let y = self.second_float(w);
                self.set_predicates(w, &format!("({} == 0.0)", modified(y, true, false)));
            }
            // Caches, and saving and restoring where the threads of a group are.
            0xef60..=0xef67 | 0xef80..=0xef87 | 0xebf0..=0xebf7 | 0xe370..=0xe39f => {}
            // A product with an immediate of 32 bits, added to the register that it goes to.
            0x1000..=0x100f => {
                let (dst, a) = (bits(w, 0, 8), self.reg(bits(w, 8, 8)));
                let sum = self.reg(dst);
                self.set(dst, &format!("(({a} * {:#x}u) + {sum})", bits(w, 20, 32)));
            }
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::more_tests::{run, DONE, GUARD};
    use super::super::Stage;

    #[test]
    fn divisions_take_the_short_way() {
        let check = 0x5c88 << 48 | GUARD | 7 << 39 | 3 << 20 | 2 << 8 | 1 << 3 | 7;
        let wgsl = run(Stage::Fragment, &[check, DONE]).unwrap();
        assert!(wgsl.contains("& 0x7fffffffu) == 0.0)"), "{wgsl}");
        for w in [0xef60u64 << 48, 0xe370 << 48, 0xe380 << 48] {
            run(Stage::Fragment, &[w | GUARD, DONE]).unwrap();
        }
    }

    #[test]
    fn products_are_added_to_where_they_go() {
        let wgsl = run(Stage::Fragment, &[0x1000 << 48 | 0x1234 << 20 | GUARD | 3 << 8 | 5, DONE]).unwrap();
        assert!(wgsl.contains("((r3 * 0x1234u) + r5)"), "{wgsl}");
    }

    /// The highest bit of the third register's number once was taken for a sign.
    #[test]
    fn selects_look_at_the_right_register() {
        let select = 0x5ba6u64 << 48 | GUARD | 20 << 39 | 3 << 20 | 2 << 8 | 1;
        let wgsl = run(Stage::Fragment, &[select, DONE]).unwrap();
        assert!(wgsl.contains("r20") && !wgsl.contains("-bitcast<f32>(r20)"), "{wgsl}");
    }
}
