// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/halves.rs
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

//! Floats of 16 bits, of which a register has two. These instructions work on both at once.

use super::*;

/// Which halves an operand has: both, one of 32 bits, or the same one twice.
fn halves(value: &str, choice: u32) -> String {
    match choice {
        0 => format!("unpack2x16float({value})"),
        1 => format!("vec2f(bitcast<f32>({value}))"),
        2 => format!("unpack2x16float({value}).xx"),
        _ => format!("unpack2x16float({value}).yy"),
    }
}

/// Two halves in an immediate, whose low bits are missing.
fn immediate(w: u64) -> String {
    let (low, high) = (bits(w, 20, 9) << 6 | bits(w, 29, 1) << 15, bits(w, 30, 9) << 6 | bits(w, 56, 1) << 15);
    format!("(zero | {:#x}u)", low | high << 16)
}

fn both(v: String, absolute: bool, negative: bool) -> String {
    let v = if absolute { format!("abs({v})") } else { v };
    if negative { format!("(-{v})") } else { v }
}

/// How the second operand is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Register,
    Constant,
    Immediate,
}

impl Translator<'_> {
    /// `None` if it is not one of these.
    pub(super) fn half_operation(&mut self, w: u64, top: u32) -> Option<()> {
        use Form::*;
        let (dst, a) = (bits(w, 0, 8), bits(w, 8, 8));
        let x = self.reg(a);
        let first = halves(&x, bits(w, 47, 2));
        let long = |w: u64| format!("(zero | {:#x}u)", bits(w, 20, 32));
        let form = |register: u32| match top {
            t if t & 0xfff8 == register => Register,
            t if t & 0x80 != 0 => Constant,
            _ => Immediate,
        };
        match top {
            0x5d10..=0x5d17 | 0x7a00..=0x7bff => {
                let form = form(0x5d10);
                let first = both(first, bit(w, 44), bit(w, 43));
                let second = self.half_operand(w, form);
                self.set_halves(dst, bits(w, 49, 2), &format!("({first} + {second})"), bit(w, if form == Register { 32 } else { 52 }));
            }
            0x5d08..=0x5d0f | 0x7800..=0x79ff => {
                let form = form(0x5d08);
                let first = both(first, bit(w, 44), form != Register && bit(w, 43));
                let second = if form == Constant {
                    // Its sign is that of the first one.
                    let y = self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4);
                    both(halves(&y, 1), bit(w, 54), false)
                } else {
                    self.half_operand(w, form)
                };
                self.set_halves(dst, bits(w, 49, 2), &format!("({first} * {second})"), bit(w, if form == Register { 32 } else { 52 }));
            }
            // With an immediate of 32 bits.
            0x2c00..=0x2dff => {
                let first = both(halves(&x, bits(w, 53, 2)), bit(w, 56), bit(w, 55));
                self.set_halves(dst, 0, &format!("({first} + unpack2x16float({}))", long(w)), bit(w, 52));
            }
            0x2a00..=0x2bff => {
                let first = halves(&x, bits(w, 53, 2));
                self.set_halves(dst, 0, &format!("({first} * unpack2x16float({}))", long(w)), bit(w, 52));
            }
            0x2800..=0x29ff => {
                let (first, z) = (halves(&x, bits(w, 53, 2)), self.reg(dst));
                let z = both(halves(&z, 0), false, bit(w, 52));
                self.set_halves(dst, 0, &format!("({first} * unpack2x16float({}) + {z})", long(w)), false);
            }
            // A product and a sum.
            0x5d00..=0x5d07 => {
                let (y, z) = (self.reg(bits(w, 20, 8)), self.reg(bits(w, 39, 8)));
                let y = both(halves(&y, bits(w, 28, 2)), false, bit(w, 31));
                let z = both(halves(&z, bits(w, 35, 2)), false, bit(w, 30));
                self.set_halves(dst, bits(w, 49, 2), &format!("({first} * {y} + {z})"), bit(w, 32));
            }
            0x6000..=0x67ff | 0x7000..=0x77ff => {
                let register = self.reg(bits(w, 39, 8));
                let register = halves(&register, bits(w, 53, 2));
                let other = if top & 0xf980 == 0x7000 {
                    halves(&immediate(w), 0)
                } else {
                    let c = self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4);
                    halves(&c, 1)
                };
                let (y, z) = if top < 0x7000 { (register, other) } else { (other, register) };
                let minus_y = bit(w, 56) && top & 0xf980 != 0x7000;
                let (y, z) = (both(y, false, minus_y), both(z, false, bit(w, 51)));
                self.set_halves(dst, bits(w, 49, 2), &format!("({first} * {y} + {z})"), bit(w, 52));
            }
            // Comparisons into a register, half by half.
            0x5d18..=0x5d1f | 0x7c00..=0x7dff => {
                let form = form(0x5d18);
                self.compare_halves(w, form, first);
                let one = bit(w, if form == Register { 49 } else { 53 });
                let yes = if one { "0x3c00u" } else { "0xffffu" };
                self.set(dst, &format!("(select(0u, {yes}, c.x) | select(0u, {yes}, c.y) << 16u)"));
                self.emit(format_args!("}}"));
            }
            // And into predicates: whether both are true and its opposite, or one for each half.
            0x5d20..=0x5d27 | 0x7e00..=0x7fff => {
                let form = form(0x5d20);
                self.compare_halves(w, form, first);
                let together = bit(w, if form == Register { 49 } else { 53 });
                let values = if together { ["(c.x && c.y)", "!(c.x && c.y)"] } else { ["c.x", "c.y"] };
                for (p, value) in [bits(w, 3, 3), bits(w, 0, 3)].into_iter().zip(values) {
                    if p as u8 != TRUE {
                        let p = self.predicate(p, false);
                        self.emit(format_args!("{p} = {value};"));
                    }
                }
                self.emit(format_args!("}}"));
            }
            _ => return None,
        }
        Some(())
    }

    /// The second operand of most of them.
    fn half_operand(&mut self, w: u64, form: Form) -> String {
        match form {
            Form::Register => {
                let y = self.reg(bits(w, 20, 8));
                both(halves(&y, bits(w, 28, 2)), bit(w, 30), bit(w, 31))
            }
            Form::Constant => {
                let y = self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4);
                both(halves(&y, 1), bit(w, 54), bit(w, 56))
            }
            Form::Immediate => halves(&immediate(w), 0),
        }
    }

    /// Opens a block in which `c` has the result for each half, joined with a predicate.
    fn compare_halves(&mut self, w: u64, form: Form, first: String) {
        let first = both(first, bit(w, 44), bit(w, 43));
        let second = self.half_operand(w, form);
        let kind = bits(w, if form == Form::Register { 35 } else { 49 }, 4);
        let (with, join) = (self.predicate(bits(w, 39, 3), bit(w, 42)), joint(bits(w, 45, 2)));
        self.emit(format_args!("{{ let x = {first}; let y = {second}; let q = {with};"));
        let [low, high] = ["x", "y"].map(|part| compare(kind, &format!("x.{part}"), &format!("y.{part}")));
        self.emit(format_args!("let c = vec2<bool>({low} {join} q, {high} {join} q);"));
    }

    /// Writes a result: both halves, a float of 32 bits, or only one half.
    fn set_halves(&mut self, dst: u32, way: u32, value: &str, sat: bool) {
        let value = if sat { format!("clamp({value}, vec2f(0.0), vec2f(1.0))") } else { value.into() };
        if way == 1 {
            return self.set_float(dst, &format!("{value}.x"), false);
        }
        let old = self.reg(dst);
        let packed = format!("pack2x16float({value})");
        match way {
            0 => self.set(dst, &packed),
            2 => self.set(dst, &format!("({old} & 0xffff0000u | {packed} & 0xffffu)")),
            _ => self.set(dst, &format!("({old} & 0xffffu | {packed} & 0xffff0000u)")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::more_tests::{run, DONE, GUARD};
    use super::*;

    #[test]
    fn halves_are_added_multiplied_and_compared() {
        // Half of register 2 minus zero, as a float.
        let wgsl = run(Stage::Fragment, &[0x5d13_0000_aff7_0201 & !(0xff << 8) | 2 << 8, DONE]).unwrap();
        assert!(wgsl.contains(".xx") && wgsl.contains(".x"), "{wgsl}");
        let all = [0x5d00, 0x5d08, 0x5d10, 0x5d18, 0x5d20, 0x2800, 0x2a00, 0x2c00, 0x6000, 0x7000, 0x7080, 0x7100, 0x7180];
        let all = all.into_iter().chain([0x7800, 0x7880, 0x7a00, 0x7a80, 0x7c00, 0x7c80, 0x7e00, 0x7e80]);
        for top in all {
            for ways in [0u64, 0x3 << 47 | 0x3 << 43, 0x3 << 49, 0x7 << 28, 0xf << 35 | 1 << 32, 1 << 52] {
                // This is part of the name of those with registers.
                if ways == 1 << 52 && top >> 8 == 0x5d {
                    continue;
                }
                let w = top << 48 | ways | GUARD | 3 << 20 | 2 << 8 | 1;
                run(Stage::Fragment, &[w, DONE]).unwrap_or_else(|e| panic!("{top:#x} {ways:#x}: {e}"));
            }
        }
    }

    #[test]
    fn immediates_have_two_halves() {
        // 1.0 and -2.0 without their lowest bits.
        let w = (0x3c00u64 >> 6) << 20 | (0x4000u64 >> 6) << 30 | 1 << 56;
        assert_eq!(immediate(w), "(zero | 0xc0003c00u)");
    }
}
