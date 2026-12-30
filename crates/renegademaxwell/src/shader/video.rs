// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/video.rs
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

//! Instructions that are there for video, and work on bytes, halves or whole words. Compilers like the ones that do two
//! things at once, such as the largest of three numbers.

use super::*;

/// A byte, a half or all of a value, with or without a sign.
fn part(value: String, choice: u32, signed: bool) -> Option<String> {
    let (from, size) = match choice {
        0..=3 => (choice * 8, 8),
        4 | 5 => ((choice - 4) * 16, 16),
        6 => return Some(value),
        _ => return None,
    };
    Some(if signed {
        format!("bitcast<u32>(extractBits(bitcast<i32>({value}), {from}u, {size}u))")
    } else {
        format!("extractBits({value}, {from}u, {size}u)")
    })
}

/// The smaller or larger one of two numbers.
fn limit(x: &str, y: &str, larger: bool, signed: bool) -> String {
    let function = if larger { "max" } else { "min" };
    match signed {
        true => format!("bitcast<u32>({function}(bitcast<i32>({x}), bitcast<i32>({y})))"),
        false => format!("{function}({x}, {y})"),
    }
}

impl Translator<'_> {
    /// `None` if it is not one of these.
    pub(super) fn video_operation(&mut self, w: u64, top: u32) -> Option<()> {
        if !matches!(top, 0x3a00..=0x3bff | 0x5f00..=0x5fff | 0x50f0..=0x50f7) {
            return None;
        }
        let (dst, signed) = (bits(w, 0, 8), bit(w, 48) || bit(w, 49));
        let x = self.reg(bits(w, 8, 8));
        let x = part(x, bits(w, 36, 3), bit(w, 48))?;
        let y = if bit(w, 50) {
            let y = self.reg(bits(w, 20, 8));
            part(y, bits(w, 28, 3), bit(w, 49))?
        } else if bit(w, 49) {
            format!("{:#x}u", bits(w, 20, 16) as u16 as i16 as i32 as u32)
        } else {
            format!("{:#x}u", bits(w, 20, 16))
        };
        match top {
            // The smaller or larger one, and then another step with a third number.
            0x3a00..=0x3bff if !bit(w, 55) => {
                let (first, z) = (limit(&x, &y, bit(w, 56), signed), self.reg(bits(w, 39, 8)));
                let value = match bits(w, 51, 3) {
                    4 => format!("({first} + {z})"),
                    way @ (5 | 6) => limit(&first, &z, way == 6, bit(w, 54)),
                    _ => return None,
                };
                self.set(dst, &value);
                self.flags_of(bit(w, 47), &super::value_of(dst));
            }
            // A product and a sum, without moving it.
            0x5f00..=0x5fff if bits(w, 51, 2) == 0 && !bit(w, 55) => {
                let z = self.reg(bits(w, 39, 8));
                let (product, z) = (opposite(format!("({x} * {y})"), bit(w, 54)), opposite(z, bit(w, 53)));
                self.set(dst, &format!("({product} + {z})"));
                self.flags_of(bit(w, 47), &super::value_of(dst));
            }
            0x50f0..=0x50f7 => {
                let sign = ["", "<", "==", "<=", ">", "!=", ">=", ""][bits(w, 43, 3) as usize];
                let compared = match (bits(w, 43, 3), signed) {
                    (0, _) => "false".into(),
                    (7, _) => "true".into(),
                    (_, true) => format!("(bitcast<i32>({x}) {sign} bitcast<i32>({y}))"),
                    (_, false) => format!("({x} {sign} {y})"),
                };
                self.set_predicates(w, &compared);
            }
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::more_tests::{run, DONE};
    use super::*;

    #[test]
    fn the_largest_of_three() {
        let wgsl = run(Stage::Fragment, &[0x3b34_0860_60d7_0f05, DONE]).unwrap();
        assert!(wgsl.contains("max(max("), "{wgsl}");
        // Bytes, an immediate with a sign, a product and a comparison.
        for w in [0x3a23_0800_0ff7_0f05u64, 0x5f07_0860_60d7_0f05, 0x50f4_0b80_60d7_0f07, 0x3b77_0850_50d7_0f05] {
            run(Stage::Fragment, &[w, DONE]).unwrap_or_else(|e| panic!("{w:#x}: {e}"));
        }
    }
}
