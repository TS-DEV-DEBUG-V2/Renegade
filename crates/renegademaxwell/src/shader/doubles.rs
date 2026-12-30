// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/doubles.rs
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

//! Floats of 64 bits, which the host does not have. Each is a pair of registers, and all of their arithmetic is done with
//! whole numbers. Results are rounded to the nearest one, and the smallest numbers, those without a leading 1, are zero.

use super::*;

/// The size of 64 bits in conversions.
const LONG: u32 = 3;

/// `x` is the lower and `y` the upper half. In between, a number is a sign, an exponent and 64 bits of which the first one is
/// set, and exponents count from 1023.
pub(super) const FUNCTIONS: &str = "
fn d_exponent(x: vec2u) -> i32 { return i32(x.y >> 20u & 0x7ffu); }
fn d_is_nan(x: vec2u) -> bool { return d_exponent(x) == 2047 && ((x.y & 0xfffffu) | x.x) != 0u; }
fn d_digits(x: vec2u) -> vec2u {
    if (d_exponent(x) == 0) { return vec2u(); }
    return vec2u(x.x << 11u, 0x80000000u | (x.y & 0xfffffu) << 11u | x.x >> 21u);
}
fn d_left(x: vec2u, by: u32) -> vec2u {
    if (by == 0u) { return x; }
    if (by >= 64u) { return vec2u(); }
    if (by >= 32u) { return vec2u(0u, x.x << (by - 32u)); }
    return vec2u(x.x << by, x.y << by | x.x >> (32u - by));
}
fn d_right(x: vec2u, by: u32) -> vec2u {
    if (by == 0u) { return x; }
    if (by >= 64u) { return vec2u(); }
    if (by >= 32u) { return vec2u(x.y >> (by - 32u), 0u); }
    return vec2u(x.x >> by | x.y << (32u - by), x.y >> by);
}
fn d_make(sign: u32, power: i32, digits: vec2u) -> vec2u {
    if ((digits.x | digits.y) == 0u) { return vec2u(0u, sign); }
    var zeros = countLeadingZeros(digits.y);
    if (digits.y == 0u) { zeros = 32u + countLeadingZeros(digits.x); }
    let m = d_left(digits, zeros);
    var e = power - i32(zeros);
    var low = m.x + 0x400u;
    var high = m.y + u32(low < m.x);
    if (high < m.y) { high = 0x80000000u; e += 1; }
    if ((m.x & 0x7ffu) == 0x400u) { low &= 0xfffff7ffu; }
    if (e <= 0) { return vec2u(0u, sign); }
    if (e >= 2047) { return vec2u(0u, sign | 0x7ff00000u); }
    return vec2u(low >> 11u | high << 21u, sign | u32(e) << 20u | (high >> 11u & 0xfffffu));
}
fn d_add(a: vec2u, b: vec2u) -> vec2u {
    let nan = vec2u(0u, 0x7ff80000u);
    if (d_is_nan(a) || d_is_nan(b)) { return nan; }
    let ha = a.y & 0x7fffffffu; let hb = b.y & 0x7fffffffu;
    let swap = ha < hb || (ha == hb && a.x < b.x);
    let x = select(a, b, swap); let y = select(b, a, swap);
    let same = ((x.y ^ y.y) >> 31u) == 0u;
    if (d_exponent(x) == 2047) {
        if (d_exponent(y) == 2047 && !same) { return nan; }
        return x;
    }
    let sign = x.y & 0x80000000u;
    let m = d_right(d_digits(x), 1u);
    let whole = d_right(d_digits(y), 1u);
    let by = u32(d_exponent(x) - d_exponent(y));
    var n = d_right(whole, by);
    let back = d_left(n, by);
    // What was shifted out still decides about rounding.
    if (back.x != whole.x || back.y != whole.y) { n.x |= 1u; }
    var s: vec2u;
    if (same) {
        let low = m.x + n.x;
        s = vec2u(low, m.y + n.y + u32(low < m.x));
    } else {
        s = vec2u(m.x - n.x, m.y - n.y - u32(m.x < n.x));
    }
    if ((s.x | s.y) == 0u) { return vec2u(0u, select(0u, sign, same)); }
    return d_make(sign, d_exponent(x) + 1, s);
}
fn d_multiply(a: vec2u, b: vec2u) -> vec2u {
    let sign = (a.y ^ b.y) & 0x80000000u;
    let ea = d_exponent(a); let eb = d_exponent(b);
    if (d_is_nan(a) || d_is_nan(b)) { return vec2u(0u, 0x7ff80000u); }
    if (ea == 2047 || eb == 2047) {
        if (ea == 0 || eb == 0) { return vec2u(0u, 0x7ff80000u); }
        return vec2u(0u, sign | 0x7ff00000u);
    }
    if (ea == 0 || eb == 0) { return vec2u(0u, sign); }
    let x = d_digits(a); let y = d_digits(b);
    let one = vec2u(x.y * y.x, high_product(x.y, y.x, false, false));
    let two = vec2u(x.x * y.y, high_product(x.x, y.y, false, false));
    let first = sum(one.x, two.x, 0u);
    let second = sum(first.x, high_product(x.x, y.x, false, false), 0u);
    let low = sum(x.y * y.y, one.y, 0u);
    let lower = sum(low.x, two.y, first.y);
    let lowest = sum(lower.x, second.y, 0u);
    let top = high_product(x.y, y.y, false, false) + low.y + lower.y + lowest.y;
    let rest = u32((second.x | x.x * y.x) != 0u);
    return d_make(sign, ea + eb - 1022, vec2u(lowest.x | rest, top));
}
// Which one of these it is: less, equal, greater, or not comparable.
fn d_order(a: vec2u, b: vec2u) -> u32 {
    if (d_is_nan(a) || d_is_nan(b)) { return 8u; }
    let zeros = vec2<bool>(d_exponent(a) == 0, d_exponent(b) == 0);
    if (all(zeros)) { return 2u; }
    let x = select(a, vec2u(0u, a.y & 0x80000000u), zeros.x); let y = select(b, vec2u(0u, b.y & 0x80000000u), zeros.y);
    if (x.x == y.x && x.y == y.y) { return 2u; }
    let minus = x.y >> 31u != 0u;
    if (minus != (y.y >> 31u != 0u)) { return select(4u, 1u, minus); }
    let less = x.y < y.y || (x.y == y.y && x.x < y.x);
    return select(4u, 1u, less != minus);
}
fn d_least(a: vec2u, b: vec2u, least: bool) -> vec2u {
    if (d_is_nan(a)) { return b; }
    if (d_is_nan(b)) { return a; }
    return select(b, a, (d_order(a, b) == 1u) == least);
}
fn d_from_float(x: u32) -> vec2u {
    let e = x >> 23u & 255u;
    let sign = x & 0x80000000u;
    if (e == 0u) { return vec2u(0u, sign); }
    let power = select(e + 896u, 2047u, e == 255u);
    return vec2u(x << 29u, sign | power << 20u | (x >> 3u & 0xfffffu));
}
fn d_to_float(x: vec2u) -> u32 {
    let sign = x.y & 0x80000000u;
    if (d_is_nan(x)) { return 0x7fc00000u; }
    let m = d_digits(x);
    var top = m.y >> 8u;
    let rest = m.y & 255u;
    if (rest > 128u || (rest == 128u && (m.x != 0u || (top & 1u) != 0u))) { top += 1u; }
    var e = d_exponent(x) - 896;
    if (top == 0x1000000u) { top = 0x800000u; e += 1; }
    if (e <= 0) { return sign; }
    if (e >= 255) { return sign | 0x7f800000u; }
    return sign | u32(e) << 23u | (top & 0x7fffffu);
}
// The size of the whole number next to it: the nearest, the one below, the one above, or the one closer to zero.
fn d_whole(x: vec2u, way: u32) -> vec2u {
    let e = d_exponent(x);
    let m = d_digits(x);
    let after = 1086 - e;
    if (after < 0) { return vec2u(0xffffffffu, 0xffffffffu); }
    var whole = vec2u(); var rest = vec2u();
    if (after < 64) { whole = d_right(m, u32(after)); rest = d_left(m, 64u - u32(after)); }
    else if (after == 64) { rest = m; }
    else { rest = vec2u(min(m.y, 1u), 0u); }
    let any = (rest.x | rest.y) != 0u;
    let minus = x.y >> 31u != 0u;
    var more = false;
    if (way == 0u) { more = rest.y > 0x80000000u || (rest.y == 0x80000000u && (rest.x != 0u || (whole.x & 1u) != 0u)); }
    if (way == 1u) { more = any && minus; }
    if (way == 2u) { more = any && !minus; }
    if (more) { whole = vec2u(whole.x + 1u, whole.y + u32(whole.x == 0xffffffffu)); }
    return whole;
}
fn d_round(x: vec2u, way: u32) -> vec2u {
    if (d_exponent(x) >= 1075) { return x; }
    return d_make(x.y & 0x80000000u, 1086, d_whole(x, way));
}
fn d_from_whole(x: vec2u, is_signed: bool) -> vec2u {
    if (is_signed && x.y >> 31u != 0u) { return d_make(0x80000000u, 1086, vec2u(0u - x.x, ~x.y + u32(x.x == 0u))); }
    return d_make(0u, 1086, x);
}
// Numbers that are too large become the largest one.
fn d_to_whole(x: vec2u, way: u32, is_signed: bool, is_long: bool) -> vec2u {
    if (d_is_nan(x)) { return vec2u(); }
    let minus = x.y >> 31u != 0u;
    let size = d_whole(x, way);
    if (!is_signed) {
        if (minus) { return vec2u(); }
        if (!is_long && size.y != 0u) { return vec2u(0xffffffffu, 0u); }
        return size;
    }
    let most = select(0x7fffffffu, 0x80000000u, minus);
    var kept = size;
    if (is_long) {
        if (size.y >= 0x80000000u) { kept = vec2u(select(0xffffffffu, 0u, minus), most); }
    } else if (size.y != 0u || size.x > most) {
        kept = vec2u(most, 0u);
    }
    if (minus) { return vec2u(0u - kept.x, ~kept.y + u32(kept.x == 0u)); }
    return kept;
}
// The upper half of 1 / x and of 1 / sqrt(x), from the upper half of x. Programs make them more precise themselves.
fn d_reciprocal(high: u32) -> u32 {
    let x = vec2u(0u, high);
    let sign = high & 0x80000000u;
    let e = d_exponent(x);
    if (d_is_nan(x)) { return high; }
    if (e == 0) { return sign | 0x7ff00000u; }
    let part = d_from_float(bitcast<u32>(1.0 / bitcast<f32>(0x3f800000u | (high & 0xfffffu) << 3u)));
    let power = d_exponent(part) - (e - 1023);
    if (power <= 0) { return sign; }
    return sign | u32(power) << 20u | (part.y & 0xfffffu);
}
fn d_root(high: u32) -> u32 {
    let x = vec2u(0u, high);
    let e = d_exponent(x);
    if (e == 0) { return 0x7ff00000u | (high & 0x80000000u); }
    if (high >> 31u != 0u || d_is_nan(x)) { return 0x7ff80000u; }
    if (e == 2047) { return 0u; }
    let odd = u32(e - 1023) & 1u;
    let part = d_from_float(bitcast<u32>(inverseSqrt(bitcast<f32>((0x3f800000u + (odd << 23u)) | (high & 0xfffffu) << 3u))));
    let power = d_exponent(part) - (e - 1023 - i32(odd)) / 2;
    return u32(power) << 20u | (part.y & 0xfffffu);
}
";

fn changed(value: String, absolute: bool, negative: bool) -> String {
    let value = if absolute { format!("({value} & vec2u(0xffffffffu, 0x7fffffffu))") } else { value };
    if negative { format!("({value} ^ vec2u(0u, 0x80000000u))") } else { value }
}

impl Translator<'_> {
    /// Two registers that follow each other.
    fn pair(&mut self, r: u32) -> String {
        if r as u8 == ZERO { "vec2u()".into() } else { format!("vec2u({}, {})", self.reg(r), self.reg(r + 1)) }
    }

    fn set_pair(&mut self, r: u32, value: &str) {
        if r as u8 != ZERO {
            self.emit(format_args!("{{ let d = {value};"));
            self.set(r, "d.x");
            self.set(r + 1, "d.y");
            self.emit(format_args!("}}"));
        }
    }

    fn constant_pair(&mut self, w: u64) -> String {
        let (buffer, at) = (bits(w, 34, 5), bits(w, 20, 14) * 4);
        format!("vec2u({}, {})", self.constant(buffer, at), self.constant(buffer, at + 4))
    }

    fn second_pair(&mut self, w: u64) -> String {
        match w >> 60 {
            5 => self.pair(bits(w, 20, 8)),
            4 => self.constant_pair(w),
            _ => format!("vec2u(0u, {})", self.second(w)),
        }
    }

    /// The upper half of 1 / x or of 1 / sqrt(x), from that of x.
    pub(super) fn double_function(&mut self, dst: u32, is_root: bool, x: &str) {
        self.out.doubles = true;
        self.set(dst, &format!("{}(bitcast<u32>({x}))", if is_root { "d_root" } else { "d_reciprocal" }));
    }

    /// `None` if it is not about floats of 64 bits.
    pub(super) fn double_operation(&mut self, w: u64, top: u32) -> Option<()> {
        // The other forms take the second operand from a constant or have it as an immediate.
        let common = match top >> 12 {
            5 => top,
            4 => top + 0x1000,
            3 if top >> 9 == 0x1b => (top & !0x100) + 0x2500,
            3 => (top & !0x100) + 0x2400,
            _ => return None,
        };
        let is_immediate = top >> 12 == 3;
        let (dst, a) = (bits(w, 0, 8), bits(w, 8, 8));
        let (to, from) = (bits(w, 8, 2), bits(w, 10, 2));
        let signs = |t: &mut Self| {
            let (x, y) = (t.pair(a), t.second_pair(w));
            (changed(x, bit(w, 46), bit(w, 48)), changed(y, bit(w, 49), bit(w, 45)))
        };
        match common & !7 {
            0x5c70 => {
                let (x, y) = signs(self);
                self.set_pair(dst, &format!("d_add({x}, {y})"));
            }
            0x5c50 => {
                let (x, y) = signs(self);
                let least = self.predicate(bits(w, 39, 3), bit(w, 42));
                self.set_pair(dst, &format!("d_least({x}, {y}, {least})"));
            }
            0x5c80 => {
                let (x, y) = (self.pair(a), self.second_pair(w));
                self.set_pair(dst, &changed(format!("d_multiply({x}, {y})"), false, bit(w, 48)));
            }
            // From floats and whole numbers, and to them.
            0x5ca8 if to == LONG || from == LONG => {
                let y = match from {
                    LONG => self.second_pair(w),
                    2 => format!("d_from_float({})", self.second(w)),
                    1 => format!("d_from_float(bitcast<u32>(unpack2x16float({})[{}]))", self.second(w), bits(w, 41, 1)),
                    _ => return None,
                };
                let y = changed(y, bit(w, 49), bit(w, 45));
                let y = match bits(w, 39, 4) {
                    way @ 8..=11 => format!("d_round({y}, {}u)", way - 8),
                    _ => y,
                };
                match to {
                    LONG => self.set_pair(dst, &y),
                    2 => {
                        let y = format!("bitcast<f32>(d_to_float({y}))");
                        self.set_float(dst, &y, bit(w, 50));
                    }
                    _ => return None,
                }
            }
            0x5cb0 if from == LONG && to >= 2 => {
                let y = self.second_pair(w);
                let y = changed(y, bit(w, 49), bit(w, 45));
                let whole = format!("d_to_whole({y}, {}u, {}, {})", bits(w, 39, 2), bit(w, 12), to == LONG);
                if to == LONG { self.set_pair(dst, &whole) } else { self.set(dst, &format!("{whole}.x")) }
            }
            0x5cb8 if to == LONG || from == LONG => {
                let signed = bit(w, 13);
                let y = if from == LONG && !is_immediate {
                    self.second_pair(w)
                } else {
                    let y = self.second_integer(w);
                    let size = 8 << from.min(2);
                    let y = if signed { format!("bitcast<i32>({y})") } else { y };
                    let y = if size < 32 { format!("extractBits({y}, {}u, {size}u)", bits(w, 41, 2) * 8) } else { y };
                    if signed { format!("vec2u(vec2i({y}, {y} >> 31u))") } else { format!("vec2u({y}, 0u)") }
                };
                let y = changed(format!("d_from_whole({y}, {signed})"), bit(w, 49), bit(w, 45));
                match to {
                    LONG => self.set_pair(dst, &y),
                    2 => self.set(dst, &format!("d_to_float({y})")),
                    _ => return None,
                }
            }
            _ => match (common & !15, common) {
                // Multiply and add. The addend can be the constant instead.
                (0x5b70, _) | (_, 0x5370..=0x537f) => {
                    let x = self.pair(a);
                    let (y, z) = if top >> 8 == 0x53 {
                        (self.pair(bits(w, 39, 8)), self.constant_pair(w))
                    } else {
                        (self.second_pair(w), self.pair(bits(w, 39, 8)))
                    };
                    let (y, z) = (changed(y, false, bit(w, 48)), changed(z, false, bit(w, 49)));
                    self.set_pair(dst, &format!("d_add(d_multiply({x}, {y}), {z})"));
                }
                // Comparisons into predicates, and into a register.
                (0x5b80, _) => {
                    let (x, y) = (self.pair(a), self.second_pair(w));
                    let (x, y) = (changed(x, bit(w, 7), bit(w, 43)), changed(y, bit(w, 44), bit(w, 6)));
                    self.set_predicates(w, &format!("((d_order({x}, {y}) & {}u) != 0u)", bits(w, 48, 4)));
                }
                _ if (0x5900..=0x597f).contains(&top) || (0x4900..=0x497f).contains(&top) || top & 0xfe80 == 0x3200 => {
                    let (x, y) = (self.pair(a), self.second_pair(w));
                    let (x, y) = (changed(x, bit(w, 54), bit(w, 43)), changed(y, bit(w, 44), bit(w, 53)));
                    self.set_compared(w, &format!("((d_order({x}, {y}) & {}u) != 0u)", bits(w, 48, 4)), bit(w, 52));
                }
                _ => return None,
            },
        }
        self.out.doubles = true;
        Some(())
    }
}
