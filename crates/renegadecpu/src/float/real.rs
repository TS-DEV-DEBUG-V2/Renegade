// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/float/real.rs
//   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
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

//! ARM floating point arithmetic on raw bits: NaN handling, flushing and conversions.

const DEFAULT_NAN_MODE: u32 = 1 << 25;
const FLUSH_TO_ZERO: u32 = 1 << 24;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op { Add, Sub, Mul, MulX, Div, Max, Min, MaxNum, MinNum, AbsDiff, RecipStep, SqrtStep }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Round { Even, Up, Down, Zero, Away }

impl Round {
    /// The rounding mode in FPCR.
    pub fn current(fpcr: u32) -> Round {
        [Round::Even, Round::Up, Round::Down, Round::Zero][(fpcr >> 22 & 3) as usize]
    }
}

macro_rules! real {
    ($name:ident, $float:ty, $bits:ty, $mantissa:expr, $fma:ident) => {
        pub mod $name {
            use super::*;

            const SIGN: $bits = 1 << (<$bits>::BITS - 1);
            const INFINITY: $bits = <$float>::INFINITY.to_bits();
            const QUIET: $bits = 1 << ($mantissa - 1);
            pub const DEFAULT_NAN: $bits = INFINITY | QUIET;

            fn is_nan(v: $bits) -> bool {
                v & !SIGN > INFINITY
            }

            fn is_signaling(v: $bits) -> bool {
                is_nan(v) && v & QUIET == 0
            }

            /// Flushes denormals when FPCR asks for it.
            pub fn flush(v: $bits, fpcr: u32) -> $bits {
                if fpcr & FLUSH_TO_ZERO != 0 && v & INFINITY == 0 { v & SIGN } else { v }
            }

            /// The NaN an operation returns for these operands, if any of them is one. Signaling ones go first.
            fn nan(operands: &[$bits], fpcr: u32) -> Option<$bits> {
                let found = operands.iter().find(|&&v| is_signaling(v)).or(operands.iter().find(|&&v| is_nan(v)))?;
                Some(if fpcr & DEFAULT_NAN_MODE != 0 { DEFAULT_NAN } else { found | QUIET })
            }

            fn finish(v: $float, fpcr: u32) -> $bits {
                if v.is_nan() { DEFAULT_NAN } else { flush(v.to_bits(), fpcr) }
            }

            pub fn binary(op: Op, a: $bits, b: $bits, fpcr: u32) -> $bits {
                let (mut a, mut b) = (flush(a, fpcr), flush(b, fpcr));
                if matches!(op, Op::MaxNum | Op::MinNum) {
                    // A quiet NaN loses against a number.
                    let (quiet_a, quiet_b) = (is_nan(a) && !is_signaling(a), is_nan(b) && !is_signaling(b));
                    let worst = if op == Op::MaxNum { INFINITY | SIGN } else { INFINITY };
                    if quiet_a && !is_nan(b) {
                        a = worst;
                    } else if quiet_b && !is_nan(a) {
                        b = worst;
                    }
                }
                if let Some(nan) = nan(&[a, b], fpcr) {
                    return nan;
                }
                let (x, y) = (<$float>::from_bits(a), <$float>::from_bits(b));
                let indefinite = (x == 0.0 && y.is_infinite()) || (x.is_infinite() && y == 0.0);
                let r = match op {
                    Op::Add => x + y,
                    Op::Sub => x - y,
                    Op::AbsDiff => (x - y).abs(),
                    Op::MulX if indefinite => <$float>::from_bits((2.0 as $float).to_bits() | (a ^ b) & SIGN),
                    Op::Mul | Op::MulX => x * y,
                    Op::Div => x / y,
                    // Equal operands only differ if they are zeros of opposite signs.
                    Op::Max | Op::MaxNum if x == y => <$float>::from_bits(a & b),
                    Op::Min | Op::MinNum if x == y => <$float>::from_bits(a | b),
                    Op::Max | Op::MaxNum => if x > y { x } else { y },
                    Op::Min | Op::MinNum => if x < y { x } else { y },
                    Op::RecipStep if indefinite => 2.0,
                    Op::RecipStep => fused(-x, y, 2.0),
                    Op::SqrtStep if indefinite => 1.5,
                    Op::SqrtStep => {
                        // (3 - x * y) / 2 without rounding in between.
                        let r = fused(-x, y, 3.0);
                        if r.is_infinite() { fused(-x / 2.0, y, 1.5) } else { r / 2.0 }
                    }
                };
                finish(r, fpcr)
            }

            fn fused(a: $float, b: $float, c: $float) -> $float {
                #[cfg(target_arch = "x86_64")]
                if std::arch::is_x86_feature_detected!("fma") {
                    // SAFETY: the feature was just detected.
                    return unsafe { $fma(a, b, c) };
                }
                a.mul_add(b, c)
            }

            /// a + b * c, rounded once.
            pub fn mul_add(a: $bits, b: $bits, c: $bits, fpcr: u32) -> $bits {
                let (a, b, c) = (flush(a, fpcr), flush(b, fpcr), flush(c, fpcr));
                let (x, y) = (<$float>::from_bits(b), <$float>::from_bits(c));
                let indefinite = (x == 0.0 && y.is_infinite()) || (x.is_infinite() && y == 0.0);
                if indefinite && is_nan(a) && !is_signaling(a) {
                    return DEFAULT_NAN;
                }
                nan(&[a, b, c], fpcr).unwrap_or_else(|| finish(fused(x, y, <$float>::from_bits(a)), fpcr))
            }

            pub fn sqrt(v: $bits, fpcr: u32) -> $bits {
                let v = flush(v, fpcr);
                nan(&[v], fpcr).unwrap_or_else(|| finish(<$float>::from_bits(v).sqrt(), fpcr))
            }

            pub fn round(v: $bits, mode: Round, fpcr: u32) -> $bits {
                let v = flush(v, fpcr);
                nan(&[v], fpcr).unwrap_or_else(|| {
                    let x = <$float>::from_bits(v);
                    (match mode {
                        Round::Even => x.round_ties_even(),
                        Round::Up => x.ceil(),
                        Round::Down => x.floor(),
                        Round::Zero => x.trunc(),
                        // Not `round`, which on some hosts gets the last number below a half wrong.
                        Round::Away if (x - x.trunc()).abs() >= 0.5 => x.trunc() + (1.0 as $float).copysign(x),
                        Round::Away => x.trunc(),
                    })
                    .to_bits()
                })
            }

            pub fn negate(v: $bits) -> $bits {
                v ^ SIGN
            }

            pub fn compare(a: $bits, b: $bits, fpcr: u32) -> Option<std::cmp::Ordering> {
                <$float>::from_bits(flush(a, fpcr)).partial_cmp(&<$float>::from_bits(flush(b, fpcr)))
            }

            /// 1 / v to about 8 bits.
            pub fn recip_estimate(v: $bits, fpcr: u32) -> $bits {
                let v = flush(v, fpcr);
                if let Some(nan) = nan(&[v], fpcr) {
                    return nan;
                }
                let sign = v & SIGN;
                let x = <$float>::from_bits(v).abs();
                if x.is_infinite() {
                    return sign;
                }
                if x == 0.0 {
                    return sign | INFINITY;
                }
                let bias = <$float>::MAX_EXP - 1;
                let (mut exponent, mut fraction) = ((v & INFINITY) >> $mantissa, v & ((1 << $mantissa) - 1));
                let mut e = exponent as i32;
                if exponent == 0 {
                    if fraction >> ($mantissa - 2) == 0 {
                        // The result is too large.
                        return sign | INFINITY;
                    }
                    if fraction >> ($mantissa - 1) == 0 {
                        e = -1;
                        fraction <<= 2;
                    } else {
                        fraction <<= 1;
                    }
                    fraction &= (1 << $mantissa) - 1;
                }
                let estimate = super::recip_table(0x100 | (fraction >> ($mantissa - 8)) as u32);
                let mut result = ((estimate & 0xff) as $bits) << ($mantissa - 8);
                let result_exponent = 2 * bias - 1 - e;
                if result_exponent <= 0 {
                    if fpcr & FLUSH_TO_ZERO != 0 {
                        return sign;
                    }
                    result = (result | 1 << $mantissa) >> (1 - result_exponent);
                    exponent = 0;
                } else {
                    exponent = result_exponent as $bits;
                }
                sign | exponent << $mantissa | result
            }

            /// 1 / sqrt(v) to about 8 bits.
            pub fn sqrt_estimate(v: $bits, fpcr: u32) -> $bits {
                let v = flush(v, fpcr);
                if let Some(nan) = nan(&[v], fpcr) {
                    return nan;
                }
                if v & !SIGN == 0 {
                    return v | INFINITY;
                }
                if v & SIGN != 0 {
                    return DEFAULT_NAN;
                }
                if v == INFINITY {
                    return 0;
                }
                let bias = <$float>::MAX_EXP - 1;
                let (mut e, mut fraction) = ((v >> $mantissa) as i32, v & ((1 << $mantissa) - 1));
                if e == 0 {
                    while fraction >> ($mantissa - 1) == 0 {
                        fraction <<= 1;
                        e -= 1;
                    }
                    fraction = fraction << 1 & ((1 << $mantissa) - 1);
                }
                let scaled = if e & 1 == 0 {
                    0x100 | (fraction >> ($mantissa - 8)) as u32
                } else {
                    0x80 | (fraction >> ($mantissa - 7)) as u32
                };
                let estimate = super::sqrt_table(scaled);
                let exponent = (3 * bias - 1 - e) / 2;
                (exponent as $bits) << $mantissa | ((estimate & 0xff) as $bits) << ($mantissa - 8)
            }

            /// FRECPX.
            pub fn recip_exponent(v: $bits, fpcr: u32) -> $bits {
                let v = flush(v, fpcr);
                nan(&[v], fpcr).unwrap_or_else(|| {
                    let exponent = v & INFINITY;
                    v & SIGN | if exponent == 0 { INFINITY - (1 << $mantissa) } else { !exponent & INFINITY }
                })
            }

            /// Rounds v * 2^fraction to an integer that saturates.
            pub fn to_int(v: $bits, mode: Round, fraction: u32, signed: bool, wide: bool, fpcr: u32) -> u64 {
                let scaled = <$float>::from_bits(flush(v, fpcr)) as f64 * 2f64.powi(fraction as i32);
                let x = f64::from_bits(super::double::round(scaled.to_bits(), mode, 0));
                match (signed, wide) {
                    (true, true) => x as i64 as u64,
                    (true, false) => x as i32 as u32 as u64,
                    (false, true) => x as u64,
                    (false, false) => x as u32 as u64,
                }
            }

            /// `v` / 2^fraction, for an integer already extended to 64 bits.
            pub fn from_int(v: u64, fraction: u32, signed: bool) -> $bits {
                let x = if signed { v as i64 as $float } else { v as $float };
                (x / (2.0 as $float).powi(fraction as i32)).to_bits()
            }
        }
    };
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "fma")]
fn fma32(a: f32, b: f32, c: f32) -> f32 {
    use std::arch::x86_64::*;
    _mm_cvtss_f32(_mm_fmadd_ss(_mm_set_ss(a), _mm_set_ss(b), _mm_set_ss(c)))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "fma")]
fn fma64(a: f64, b: f64, c: f64) -> f64 {
    use std::arch::x86_64::*;
    _mm_cvtsd_f64(_mm_fmadd_sd(_mm_set_sd(a), _mm_set_sd(b), _mm_set_sd(c)))
}

real!(single, f32, u32, 23, fma32);
real!(double, f64, u64, 52, fma64);

/// 256 to 511 in, 256 to 511 out.
pub fn recip_table(a: u32) -> u32 {
    ((1 << 19) / (a * 2 + 1)).div_ceil(2)
}

/// 128 to 511 in, 256 to 511 out.
pub fn sqrt_table(a: u32) -> u32 {
    let a = if a < 256 { a * 2 + 1 } else { ((a >> 1 << 1) + 1) * 2 };
    let mut b = 512;
    while a as u64 * (b + 1) * (b + 1) < 1 << 28 {
        b += 1;
    }
    (b as u32).div_ceil(2)
}

pub fn narrow(v: u64, fpcr: u32) -> u32 {
    let x = f64::from_bits(v);
    if x.is_nan() {
        if fpcr & DEFAULT_NAN_MODE != 0 {
            return single::DEFAULT_NAN;
        }
        return (v >> 63 << 31) as u32 | 0x7fc0_0000 | (v >> 29) as u32 & 0x3f_ffff;
    }
    single::flush((f64::from_bits(double::flush(v, fpcr)) as f32).to_bits(), fpcr)
}

pub fn widen(v: u32, fpcr: u32) -> u64 {
    let x = f32::from_bits(v);
    if x.is_nan() {
        if fpcr & DEFAULT_NAN_MODE != 0 {
            return double::DEFAULT_NAN;
        }
        return (v >> 31) as u64 * (1 << 63) | 0x7ff8 << 48 | ((v & 0x3f_ffff) as u64) << 29;
    }
    (f32::from_bits(single::flush(v, fpcr)) as f64).to_bits()
}

pub fn half_to_double(v: u16, fpcr: u32) -> u64 {
    let sign = (v >> 15) as u64 * (1 << 63);
    let (exponent, fraction) = (v >> 10 & 31, (v & 0x3ff) as u64);
    match exponent {
        31 if fraction != 0 && fpcr & DEFAULT_NAN_MODE != 0 => double::DEFAULT_NAN,
        31 if fraction != 0 => sign | 0x7ff8 << 48 | fraction << 42,
        31 => sign | 0x7ff << 52,
        0 => sign | (fraction as f64 / (1u32 << 24) as f64).to_bits(),
        _ => sign | (exponent as u64 + 1023 - 15) << 52 | fraction << 42,
    }
}

pub fn double_to_half(v: u64, fpcr: u32) -> u16 {
    let sign = (v >> 63 << 15) as u16;
    let x = f64::from_bits(v).abs();
    if x.is_nan() {
        return if fpcr & DEFAULT_NAN_MODE != 0 { 0x7e00 } else { sign | 0x7e00 | (v >> 42) as u16 & 0x1ff };
    }
    if x >= 65520.0 {
        return sign | 0x7c00;
    }
    if x < 2f64.powi(-14) {
        return sign | (x * (1u32 << 24) as f64).round_ties_even() as u16;
    }
    let bits = x.to_bits();
    let exponent = (bits >> 52) as i32 - 1023;
    let fraction = (x / 2f64.powi(exponent) * 1024.0).round_ties_even() as i32;
    // A fraction that rounds up to 2048 carries into the exponent.
    sign | (((exponent + 14) << 10) + fraction) as u16
}
