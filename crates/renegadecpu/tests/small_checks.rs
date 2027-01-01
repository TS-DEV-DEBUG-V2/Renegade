// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/tests/small_checks.rs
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


//! Runs single 32-bit ARM instructions, as ARM and as Thumb, and compares them with what they should do.
//!
//! `tools/assemble32.sh` has this write the instructions as text, and assembles them.
#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]

use renegadecpu::arm32;
use renegadecpu::jit::Jit;
use renegadecpu::mem::{Memory, Perm};
use renegadecpu::{interp, Cpu, Flags, Stop};

const CODE: u32 = 0x20_0000;
const DATA: u32 = 0x40_0000;
const END: u32 = 0xffff_0000;
/// Bytes for each instruction and its return.
const SLOT: usize = 8;
const MEMORY: usize = 256;

#[derive(Clone, PartialEq, Debug)]
struct State {
    r: [u32; 15],
    v: [u8; 256],
    /// N, Z, C and V.
    flags: u32,
    mem: Vec<u8>,
}

type Model = Box<dyn Fn(&mut State)>;

struct Check {
    text: String,
    model: Model,
}

// Lanes of vectors.

/// The bytes of a D or Q register.
#[derive(Clone, Copy, PartialEq)]
enum Reg { D(usize), Q(usize) }

use Reg::{D, Q};

impl Reg {
    fn range(self) -> std::ops::Range<usize> {
        match self {
            D(n) => n * 8..n * 8 + 8,
            Q(n) => n * 16..n * 16 + 16,
        }
    }
    fn name(self) -> String {
        match self {
            D(n) => format!("d{n}"),
            Q(n) => format!("q{n}"),
        }
    }
}

fn lanes(s: &State, r: Reg, bits: usize, signed: bool) -> Vec<i128> {
    let take = |c: &[u8]| {
        let v = c.iter().rev().fold(0i128, |v, &b| v << 8 | b as i128);
        if signed && v >> (bits - 1) & 1 != 0 { v - (1 << bits) } else { v }
    };
    s.v[r.range()].chunks(bits / 8).map(take).collect()
}

fn put(s: &mut State, r: Reg, bits: usize, lanes: &[i128]) {
    let bytes: Vec<u8> = lanes.iter().flat_map(|v| v.to_le_bytes()[..bits / 8].to_vec()).collect();
    assert_eq!(bytes.len(), r.range().len());
    s.v[r.range()].copy_from_slice(&bytes);
}

fn floats(s: &State, r: Reg) -> Vec<f32> {
    lanes(s, r, 32, false).into_iter().map(|v| f32::from_bits(v as u32)).collect()
}

fn put_floats(s: &mut State, r: Reg, v: &[f32]) {
    put(s, r, 32, &v.iter().map(|v| v.to_bits() as i128).collect::<Vec<_>>());
}

fn saturate(v: i128, bits: usize, signed: bool) -> i128 {
    if signed { v.clamp(-(1 << (bits - 1)), (1 << (bits - 1)) - 1) } else { v.clamp(0, (1 << bits) - 1) }
}

/// Shifts to the left, or to the right for negative amounts, and rounds then if asked.
fn shift(v: i128, by: i128, round: bool) -> i128 {
    if by >= 0 {
        // No lane is longer.
        return if by > 63 { if v == 0 { 0 } else { v.signum() << 100 } } else { v << by };
    }
    let by = (-by).min(100) as u32;
    (v + if round { 1 << (by - 1) } else { 0 }) >> by
}

/// A product and a sum that are rounded once. What the C library of some hosts has for this rounds twice.
fn fused(a: f32, b: f32, c: f32) -> f32 {
    // The product fits. What the sum loses only says to which side of it the exact one is.
    let (p, c) = (a as f64 * b as f64, c as f64);
    let sum = p + c;
    let part = sum - p;
    let lost = (p - (sum - part)) + (c - part);
    if lost == 0.0 || sum.to_bits() & 1 != 0 || !sum.is_finite() {
        return sum as f32;
    }
    // An odd last bit keeps it from looking like the middle between two results.
    f64::from_bits(if (lost > 0.0) == (sum > 0.0) { sum.to_bits() + 1 } else { sum.to_bits() - 1 }) as f32
}

struct List(Vec<Check>);

const SETS: [[usize; 3]; 3] = [[1, 2, 3], [9, 14, 5], [3, 3, 12]];

impl List {
    fn add(&mut self, text: String, model: impl Fn(&mut State) + 'static) {
        self.0.push(Check { text, model: Box::new(model) });
    }

    /// Lane by lane, from the old result and both operands.
    fn three(&mut self, name: &str, kind: &str, bits: usize, signed: bool, only_d: bool, f: fn(i128, i128, i128, usize) -> i128) {
        for (i, [d, n, m]) in SETS.into_iter().enumerate() {
            for r in [D as fn(usize) -> Reg, Q] {
                if only_d && r(0) == Q(0) {
                    continue;
                }
                // High and odd ones too.
                let more = if r(0) == D(0) { 16 * (i & 1) } else { 0 };
                let (d, n, m) = (r(d + more), r(n), r(m + more / 2));
                self.add(format!("{name}.{kind}{bits} {}, {}, {}", d.name(), n.name(), m.name()), move |s| {
                    let [o, a, b] = [d, n, m].map(|r| lanes(s, r, bits, signed));
                    let out: Vec<_> = (0..o.len()).map(|i| f(o[i], a[i], b[i], bits)).collect();
                    put(s, d, bits, &out);
                });
            }
        }
    }

    fn real_three(&mut self, name: &str, f: fn(f32, f32, f32) -> f32) {
        for [d, n, m] in SETS {
            for r in [D as fn(usize) -> Reg, Q] {
                let (d, n, m) = (r(d), r(n), r(m));
                self.add(format!("{name}.f32 {}, {}, {}", d.name(), n.name(), m.name()), move |s| {
                    let [o, a, b] = [d, n, m].map(|r| floats(s, r));
                    put_floats(s, d, &(0..o.len()).map(|i| f(o[i], a[i], b[i])).collect::<Vec<_>>());
                });
            }
        }
    }

    /// One operand, of the same size.
    fn two(&mut self, text: &str, bits: usize, signed: bool, f: fn(i128, i128, usize) -> i128) {
        for (d, m) in [(D(5), D(18)), (D(20), D(3)), (Q(1), Q(13)), (Q(8), Q(8))] {
            self.add(text.replace('D', &d.name()).replace('M', &m.name()), move |s| {
                let (o, a) = (lanes(s, d, bits, signed), lanes(s, m, bits, signed));
                put(s, d, bits, &(0..o.len()).map(|i| f(o[i], a[i], bits)).collect::<Vec<_>>());
            });
        }
    }

    /// Anything else with vectors, as bytes of the old result and the operands.
    fn whole(&mut self, text: String, regs: Vec<Reg>, f: impl Fn(&[Vec<u8>]) -> Vec<Vec<u8>> + 'static) {
        self.add(text, move |s| {
            let old: Vec<Vec<u8>> = regs.iter().map(|r| s.v[r.range()].to_vec()).collect();
            for (r, new) in regs.iter().zip(f(&old)) {
                s.v[r.range()].copy_from_slice(&new);
            }
        });
    }

    /// Products and sums that are wider than the operands, or the other way around.
    fn widths(&mut self, name: &str, bits: usize, signed: bool, shape: [usize; 3], f: fn(i128, i128, i128, usize) -> i128) {
        for [d, n, m] in [[1, 4, 7], [10, 21, 30]] {
            let reg = |wide, n| if wide == 2 { Q(n / 2) } else { D(n) };
            let (d, n, m) = (if shape[0] == 2 { Q(d) } else { D(d) }, reg(shape[1], n), reg(shape[2], m));
            self.add(format!("{name} {}, {}, {}", d.name(), n.name(), m.name()), move |s| {
                let (o, a, b) =
                    (lanes(s, d, bits * shape[0], signed), lanes(s, n, bits * shape[1], signed), lanes(s, m, bits * shape[2], signed));
                put(s, d, bits * shape[0], &(0..o.len()).map(|i| f(o[i], a[i], b[i], bits)).collect::<Vec<_>>());
            });
        }
    }
}

fn vectors(l: &mut List) {
    for bits in [8, 16, 32, 64] {
        l.three("vadd", "i", bits, false, false, |_, a, b, _| a + b);
        l.three("vsub", "i", bits, false, false, |_, a, b, _| a - b);
        for signed in [true, false] {
            let kind = if signed { "s" } else { "u" };
            if signed {
                l.three("vqadd", kind, bits, true, false, |_, a, b, n| saturate(a + b, n, true));
                l.three("vqsub", kind, bits, true, false, |_, a, b, n| saturate(a - b, n, true));
                l.three("vqshl", kind, bits, true, false, |_, a, b, n| saturate(shift(a, b as i8 as i128, false), n, true));
                l.three("vqrshl", kind, bits, true, false, |_, a, b, n| saturate(shift(a, b as i8 as i128, true), n, true));
            } else {
                l.three("vqadd", kind, bits, false, false, |_, a, b, n| saturate(a + b, n, false));
                l.three("vqsub", kind, bits, false, false, |_, a, b, n| saturate(a - b, n, false));
                l.three("vqshl", kind, bits, false, false, |_, a, b, n| saturate(shift(a, b as i8 as i128, false), n, false));
                l.three("vqrshl", kind, bits, false, false, |_, a, b, n| saturate(shift(a, b as i8 as i128, true), n, false));
            }
            l.three("vshl", kind, bits, signed, false, |_, a, b, _| shift(a, b as i8 as i128, false));
            l.three("vrshl", kind, bits, signed, false, |_, a, b, _| shift(a, b as i8 as i128, true));
            if bits == 64 {
                continue;
            }
            l.three("vhadd", kind, bits, signed, false, |_, a, b, _| (a + b) >> 1);
            l.three("vrhadd", kind, bits, signed, false, |_, a, b, _| (a + b + 1) >> 1);
            l.three("vhsub", kind, bits, signed, false, |_, a, b, _| (a - b) >> 1);
            l.three("vcgt", kind, bits, signed, false, |_, a, b, _| -((a > b) as i128));
            l.three("vcge", kind, bits, signed, false, |_, a, b, _| -((a >= b) as i128));
            l.three("vmax", kind, bits, signed, false, |_, a, b, _| a.max(b));
            l.three("vmin", kind, bits, signed, false, |_, a, b, _| a.min(b));
            l.three("vabd", kind, bits, signed, false, |_, a, b, _| (a - b).abs());
            l.three("vaba", kind, bits, signed, false, |d, a, b, _| d + (a - b).abs());
            let n = |name: &str| format!("{name}.{kind}{bits}");
            l.widths(&n("vaddl"), bits, signed, [2, 1, 1], |_, a, b, _| a + b);
            l.widths(&n("vsubl"), bits, signed, [2, 1, 1], |_, a, b, _| a - b);
            l.widths(&n("vaddw"), bits, signed, [2, 2, 1], |_, a, b, _| a + b);
            l.widths(&n("vsubw"), bits, signed, [2, 2, 1], |_, a, b, _| a - b);
            l.widths(&n("vabdl"), bits, signed, [2, 1, 1], |_, a, b, _| (a - b).abs());
            l.widths(&n("vabal"), bits, signed, [2, 1, 1], |d, a, b, _| d + (a - b).abs());
            l.widths(&n("vmull"), bits, signed, [2, 1, 1], |_, a, b, _| a * b);
            l.widths(&n("vmlal"), bits, signed, [2, 1, 1], |d, a, b, _| d + a * b);
            l.widths(&n("vmlsl"), bits, signed, [2, 1, 1], |d, a, b, _| d - a * b);
            l.two(&format!("vshr.{kind}{bits} D, M, #3"), bits, signed, |_, a, _| a >> 3);
            l.two(&format!("vsra.{kind}{bits} D, M, #5"), bits, signed, |d, a, _| d + (a >> 5));
            l.two(&format!("vrshr.{kind}{bits} D, M, #{bits}"), bits, signed, |_, a, n| shift(a, -(n as i128), true));
            l.two(&format!("vrsra.{kind}{bits} D, M, #2"), bits, signed, |d, a, _| d + shift(a, -2, true));
            if signed {
                l.two(&format!("vqshl.s{bits} D, M, #4"), bits, true, |_, a, n| saturate(a << 4, n, true));
                l.two(&format!("vqshlu.s{bits} D, M, #1"), bits, true, |_, a, n| saturate(a << 1, n, false));
            } else {
                l.two(&format!("vqshl.u{bits} D, M, #4"), bits, false, |_, a, n| saturate(a << 4, n, false));
            }
            for (m, d) in [(Q(3), D(9)), (Q(12), D(24))] {
                let wide = bits * 2;
                if wide > 64 {
                    continue;
                }
                for (name, to_signed, round) in [("vqshrn", signed, false), ("vqrshrn", signed, true)] {
                    l.add(format!("{name}.{kind}{wide} {}, {}, #3", d.name(), m.name()), move |s| {
                        let v: Vec<_> =
                            lanes(s, m, wide, signed).into_iter().map(|v| saturate(shift(v, -3, round), bits, to_signed)).collect();
                        put(s, d, bits, &v);
                    });
                }
                l.add(format!("vqmovn.{kind}{wide} {}, {}", d.name(), m.name()), move |s| {
                    let v: Vec<_> = lanes(s, m, wide, signed).into_iter().map(|v| saturate(v, bits, signed)).collect();
                    put(s, d, bits, &v);
                });
                l.add(format!("vmovl.{kind}{bits} {}, {}", m.name(), d.name()), move |s| {
                    let v = lanes(s, d, bits, signed);
                    put(s, m, wide, &v);
                });
                l.add(format!("vshll.{kind}{bits} {}, {}, #5", m.name(), d.name()), move |s| {
                    let v: Vec<_> = lanes(s, d, bits, signed).into_iter().map(|v| v << 5).collect();
                    put(s, m, wide, &v);
                });
            }
            for (d, m) in [(D(7), D(20)), (Q(2), Q(9))] {
                for add in [false, true] {
                    let name = if add { "vpadal" } else { "vpaddl" };
                    l.add(format!("{name}.{kind}{bits} {}, {}", d.name(), m.name()), move |s| {
                        let old = lanes(s, d, bits * 2, signed);
                        let v: Vec<_> = lanes(s, m, bits, signed)
                            .chunks(2)
                            .zip(old)
                            .map(|(p, old)| p[0] + p[1] + if add { old } else { 0 })
                            .collect();
                        put(s, d, bits * 2, &v);
                    });
                }
            }
            for (name, f) in [("vpmax", i128::max as fn(i128, i128) -> i128), ("vpmin", i128::min)] {
                pairwise(l, format!("{name}.{kind}{bits}"), bits, signed, f);
            }
        }
        if bits == 64 {
            continue;
        }
        pairwise(l, format!("vpadd.i{bits}"), bits, false, |a, b| a + b);
        l.three("vmla", "i", bits, false, false, |d, a, b, _| d + a * b);
        l.three("vmls", "i", bits, false, false, |d, a, b, _| d - a * b);
        l.three("vmul", "i", bits, false, false, |_, a, b, _| a * b);
        l.three("vceq", "i", bits, false, false, |_, a, b, _| -((a == b) as i128));
        l.three("vtst", "", bits, false, false, |_, a, b, _| -((a & b != 0) as i128));
        if bits > 8 {
            l.three("vqdmulh", "s", bits, true, false, |_, a, b, n| saturate((a * b * 2) >> n, n, true));
            l.three("vqrdmulh", "s", bits, true, false, |_, a, b, n| saturate((a * b * 2 + (1 << (n - 1))) >> n, n, true));
            let n = |name: &str| format!("{name}.s{bits}");
            l.widths(&n("vqdmull"), bits, true, [2, 1, 1], |_, a, b, n| saturate(a * b * 2, n * 2, true));
            l.widths(&n("vqdmlal"), bits, true, [2, 1, 1], |d, a, b, n| saturate(d + saturate(a * b * 2, n * 2, true), n * 2, true));
            by_scalar(l, bits);
        }
        l.two(&format!("vshl.i{bits} D, M, #6"), bits, false, |_, a, _| a << 6);
        l.two(&format!("vsli.{bits} D, M, #3"), bits, false, |d, a, _| a << 3 | d & 7);
        l.two(&format!("vsri.{bits} D, M, #3"), bits, false, |d, a, n| a >> 3 | d & 7 << (n - 3));
        l.two(&format!("vabs.s{bits} D, M"), bits, true, |_, a, _| a.abs());
        l.two(&format!("vneg.s{bits} D, M"), bits, true, |_, a, _| -a);
        l.two(&format!("vqabs.s{bits} D, M"), bits, true, |_, a, n| saturate(a.abs(), n, true));
        l.two(&format!("vqneg.s{bits} D, M"), bits, true, |_, a, n| saturate(-a, n, true));
        l.two(&format!("vclz.i{bits} D, M"), bits, false, |_, a, n| (a as u128).leading_zeros() as i128 - 128 + n as i128);
        l.two(&format!("vcls.s{bits} D, M"), bits, true, |_, a, n| (a ^ a >> 1).cast_unsigned().leading_zeros() as i128 - 129 + n as i128);
        l.two(&format!("vcgt.s{bits} D, M, #0"), bits, true, |_, a, _| -((a > 0) as i128));
        l.two(&format!("vcge.s{bits} D, M, #0"), bits, true, |_, a, _| -((a >= 0) as i128));
        l.two(&format!("vceq.i{bits} D, M, #0"), bits, true, |_, a, _| -((a == 0) as i128));
        l.two(&format!("vcle.s{bits} D, M, #0"), bits, true, |_, a, _| -((a <= 0) as i128));
        l.two(&format!("vclt.s{bits} D, M, #0"), bits, true, |_, a, _| -((a < 0) as i128));
        let wide = bits * 2;
        if wide <= 64 {
            l.widths(&format!("vaddhn.i{wide}"), bits, false, [1, 2, 2], |_, a, b, n| (a + b) >> n);
            l.widths(&format!("vraddhn.i{wide}"), bits, false, [1, 2, 2], |_, a, b, n| (a + b + (1 << (n - 1))) >> n);
            l.widths(&format!("vsubhn.i{wide}"), bits, false, [1, 2, 2], |_, a, b, n| (a - b) >> n);
            for (d, m) in [(D(4), Q(6)), (D(31), Q(0))] {
                let mut narrow = |text: String, f: fn(i128, usize) -> i128| {
                    l.add(format!("{text} {}, {}{}", d.name(), m.name(), if text.contains("shr") { ", #4" } else { "" }), move |s| {
                        let v: Vec<_> = lanes(s, m, wide, true).into_iter().map(|v| f(v, bits)).collect();
                        put(s, d, bits, &v);
                    });
                };
                narrow(format!("vmovn.i{wide}"), |v, _| v);
                narrow(format!("vqmovun.s{wide}"), |v, n| saturate(v, n, false));
                narrow(format!("vshrn.i{wide}"), |v, _| v >> 4);
                narrow(format!("vrshrn.i{wide}"), |v, _| shift(v, -4, true));
                narrow(format!("vqshrun.s{wide}"), |v, n| saturate(v >> 4, n, false));
                narrow(format!("vqrshrun.s{wide}"), |v, n| saturate(shift(v, -4, true), n, false));
            }
        }
        rearranged(l, bits);
    }
    for (name, f) in [
        ("vand", (|_, a, b| a & b) as fn(u8, u8, u8) -> u8),
        ("vbic", |_, a, b| a & !b),
        ("vorr", |_, a, b| a | b),
        ("vorn", |_, a, b| a | !b),
        ("veor", |_, a, b| a ^ b),
        ("vbsl", |d, a, b| a & d | b & !d),
        ("vbit", |d, a, b| a & b | d & !b),
        ("vbif", |d, a, b| a & !b | d & b),
    ] {
        for [d, n, m] in [[D(3), D(8), D(21)], [Q(3), Q(8), Q(14)], [D(16), D(17), D(1)]] {
            l.whole(format!("{name} {}, {}, {}", d.name(), n.name(), m.name()), vec![d, n, m], move |v| {
                vec![(0..v[0].len()).map(|i| f(v[0][i], v[1][i], v[2][i])).collect()]
            });
        }
    }
    for (text, value) in [
        ("vmov.i32 D, #0xab", 0xabu64 | 0xab << 32),
        ("vmov.i32 D, #0xab0000", 0xab_0000 | 0xab_0000 << 32),
        ("vmvn.i32 D, #0xab00", !(0xab00 | 0xab00 << 32)),
        ("vmov.i16 D, #0x4500", 0x4500_4500_4500_4500),
        ("vmov.i8 D, #0xe7", 0xe7e7_e7e7_e7e7_e7e7),
        ("vmov.i64 D, #0xff00ff0000ffff00", 0xff00_ff00_00ff_ff00),
        ("vmov.f32 D, #-1.5", 0xbfc0_0000_bfc0_0000),
        ("vmov.i32 D, #0xabffff", 0x00ab_ffff_00ab_ffff),
    ] {
        for d in [D(6), D(23), Q(7)] {
            l.whole(text.replace('D', &d.name()), vec![d], move |v| vec![value.to_le_bytes().repeat(v[0].len() / 8)]);
        }
    }
    for d in [D(6), D(23), Q(7)] {
        l.add(format!("vorr.i32 {}, #0x1200", d.name()), move |s| {
            let v: Vec<_> = lanes(s, d, 32, false).into_iter().map(|v| v | 0x1200).collect();
            put(s, d, 32, &v);
        });
        l.add(format!("vbic.i16 {}, #0xf1", d.name()), move |s| {
            let v: Vec<_> = lanes(s, d, 16, false).into_iter().map(|v| v & !0xf1).collect();
            put(s, d, 16, &v);
        });
    }
    l.two("vcnt.8 D, M", 8, false, |_, a, _| a.count_ones() as i128);
    l.two("vmvn D, M", 8, false, |_, a, _| !a);
}

fn pairwise(l: &mut List, name: String, bits: usize, signed: bool, f: fn(i128, i128) -> i128) {
    for (d, n, m) in [(D(1), D(2), D(17)), (D(4), D(19), D(4))] {
        l.add(format!("{name} {}, {}, {}", d.name(), n.name(), m.name()), move |s| {
            let all = [lanes(s, n, bits, signed), lanes(s, m, bits, signed)].concat();
            put(s, d, bits, &all.chunks(2).map(|p| f(p[0], p[1])).collect::<Vec<_>>());
        });
    }
}

fn by_scalar(l: &mut List, bits: usize) {
    for (m, index) in [(3usize, 64 / bits - 1), (6, 0), (5, 1)] {
        for (d, n) in [(D(9), D(20)), (Q(5), Q(12))] {
            for (name, f) in [
                ("vmla.i", (|d, a, b, _| d + a * b) as fn(i128, i128, i128, usize) -> i128),
                ("vmls.i", |d, a, b, _| d - a * b),
                ("vmul.i", |_, a, b, _| a * b),
                ("vqdmulh.s", |_, a, b, n| saturate((a * b * 2) >> n, n, true)),
                ("vqrdmulh.s", |_, a, b, n| saturate((a * b * 2 + (1 << (n - 1))) >> n, n, true)),
            ] {
                l.add(format!("{name}{bits} {}, {}, d{m}[{index}]", d.name(), n.name()), move |s| {
                    let b = lanes(s, D(m), bits, true)[index];
                    let (o, a) = (lanes(s, d, bits, true), lanes(s, n, bits, true));
                    put(s, d, bits, &(0..o.len()).map(|i| f(o[i], a[i], b, bits)).collect::<Vec<_>>());
                });
            }
        }
        for signed in [true, false] {
            let kind = if signed { "s" } else { "u" };
            for (name, f) in [
                ("vmull", (|_, a, b| a * b) as fn(i128, i128, i128) -> i128),
                ("vmlal", |d, a, b| d + a * b),
                ("vmlsl", |d, a, b| d - a * b),
            ] {
                l.add(format!("{name}.{kind}{bits} q9, d5, d{m}[{index}]"), move |s| {
                    let b = lanes(s, D(m), bits, signed)[index];
                    let (o, a) = (lanes(s, Q(9), bits * 2, signed), lanes(s, D(5), bits, signed));
                    put(s, Q(9), bits * 2, &(0..o.len()).map(|i| f(o[i], a[i], b)).collect::<Vec<_>>());
                });
            }
        }
    }
}

fn groups(v: &[u8], bits: usize) -> Vec<Vec<u8>> {
    v.chunks(bits / 8).map(<[u8]>::to_vec).collect()
}

/// Lanes that move to other places.
fn rearranged(l: &mut List, bits: usize) {
    for [d, m] in [[D(2), D(25)], [D(11), D(8)], [Q(2), Q(11)]] {
        let (names, regs) = (format!("{}, {}", d.name(), m.name()), vec![d, m]);
        l.whole(format!("vtrn.{bits} {names}"), regs.clone(), move |v| {
            let (mut a, mut b) = (groups(&v[0], bits), groups(&v[1], bits));
            for i in (0..a.len()).step_by(2) {
                std::mem::swap(&mut a[i + 1], &mut b[i]);
            }
            vec![a.concat(), b.concat()]
        });
        // For two lanes the others are only other names of this.
        if bits < 32 || d == Q(2) {
            l.whole(format!("vuzp.{bits} {names}"), regs.clone(), move |v| {
                let all = groups(&v.concat(), bits);
                [0, 1].map(|odd| all.iter().skip(odd).step_by(2).flatten().copied().collect()).to_vec()
            });
            l.whole(format!("vzip.{bits} {names}"), regs.clone(), move |v| {
                let (a, b) = (groups(&v[0], bits), groups(&v[1], bits));
                let all: Vec<u8> = a.into_iter().zip(b).flat_map(|(a, b)| [a, b].concat()).collect();
                all.chunks(v[0].len()).map(<[u8]>::to_vec).collect()
            });
        }
        for whole in [16, 32, 64] {
            if whole > bits {
                l.whole(format!("vrev{whole}.{bits} {names}"), regs.clone(), move |v| {
                    let turned = v[1].chunks(whole / 8).flat_map(|c| c.chunks(bits / 8).rev().flatten().copied().collect::<Vec<_>>());
                    vec![turned.collect()]
                });
            }
        }
        for (from, index) in [(D(5), 64 / bits - 1), (D(12), 0)] {
            l.whole(format!("vdup.{bits} {}, {}[{index}]", d.name(), from.name()), vec![d, from], move |v| {
                vec![groups(&v[1], bits)[index].repeat(v[0].len() * 8 / bits)]
            });
        }
        let reg = d;
        l.add(format!("vdup.{bits} {}, r4", d.name()), move |s| {
            let v = vec![s.r[4] as i128; reg.range().len() * 8 / bits];
            put(s, reg, bits, &v);
        });
    }
    let last = 64 / bits - 1;
    for d in [6, 27] {
        l.add(format!("vmov.{bits} d{d}[{last}], r5"), move |s| {
            let mut v = lanes(s, D(d), bits, false);
            v[last] = s.r[5] as i128;
            put(s, D(d), bits, &v);
        });
        for signed in [true, false] {
            let kind = if bits == 32 { String::new() } else { if signed { "s" } else { "u" }.into() };
            l.add(format!("vmov.{kind}{bits} r6, d{d}[{last}]"), move |s| s.r[6] = lanes(s, D(d), bits, signed)[last] as u32);
        }
    }
}

fn other_vectors(l: &mut List) {
    l.whole("vswp d3, d22".into(), vec![D(3), D(22)], |v| vec![v[1].clone(), v[0].clone()]);
    l.whole("vswp q3, q9".into(), vec![Q(3), Q(9)], |v| vec![v[1].clone(), v[0].clone()]);
    for [d, n, m] in [[D(1), D(4), D(19)], [Q(1), Q(4), Q(13)]] {
        let at = if d == D(1) { 3 } else { 11 };
        l.whole(format!("vext.8 {}, {}, {}, #{at}", d.name(), n.name(), m.name()), vec![d, n, m], move |v| {
            vec![[&v[1][at..], &v[2][..at]].concat()]
        });
    }
    for count in 1..=4usize {
        for first in [3usize, 20] {
            let names: Vec<_> = (0..count).map(|i| format!("d{}", first + i)).collect();
            for keeps in [false, true] {
                let name = if keeps { "vtbx" } else { "vtbl" };
                let regs = [vec![D(9), D(14)], (0..count).map(|i| D(first + i)).collect()].concat();
                l.add(format!("{name}.8 d9, {{{}}}, d14", names.join(", ")), move |s| {
                    let old: Vec<Vec<u8>> = regs.iter().map(|r| s.v[r.range()].to_vec()).collect();
                    let table = old[2..].concat();
                    for i in 0..8 {
                        // So that some are not too large.
                        let index = old[1][i] as usize;
                        s.v[9 * 8 + i] = table.get(index).copied().unwrap_or(if keeps { old[0][i] } else { 0 });
                    }
                });
            }
        }
    }
}

fn reals(l: &mut List) {
    l.real_three("vadd", |_, a, b| a + b);
    l.real_three("vsub", |_, a, b| a - b);
    l.real_three("vmul", |_, a, b| a * b);
    l.real_three("vmla", |d, a, b| d + a * b);
    l.real_three("vmls", |d, a, b| d - a * b);
    l.real_three("vfma", |d, a, b| fused(a, b, d));
    l.real_three("vfms", |d, a, b| fused(-a, b, d));
    l.real_three("vmax", |_, a, b| a.max(b));
    l.real_three("vmin", |_, a, b| a.min(b));
    l.real_three("vabd", |_, a, b| (a - b).abs());
    l.real_three("vceq", |_, a, b| f32::from_bits(0u32.wrapping_sub((a == b) as u32)));
    l.real_three("vcge", |_, a, b| f32::from_bits(0u32.wrapping_sub((a >= b) as u32)));
    l.real_three("vcgt", |_, a, b| f32::from_bits(0u32.wrapping_sub((a > b) as u32)));
    l.real_three("vacge", |_, a, b| f32::from_bits(0u32.wrapping_sub((a.abs() >= b.abs()) as u32)));
    for (text, f) in [
        ("vabs.f32 D, M", (|a| a.abs()) as fn(f32) -> f32),
        ("vneg.f32 D, M", |a| -a),
        ("vcgt.f32 D, M, #0", |a| f32::from_bits(0u32.wrapping_sub((a > 0.0) as u32))),
        ("vclt.f32 D, M, #0", |a| f32::from_bits(0u32.wrapping_sub((a < 0.0) as u32))),
        ("vcvt.s32.f32 D, M", |a| f32::from_bits(a as i32 as u32)),
        ("vcvt.u32.f32 D, M", |a| f32::from_bits(a as u32)),
        ("vcvt.s32.f32 D, M, #4", |a| f32::from_bits((a * 16.0) as i32 as u32)),
        ("vcvt.f32.s32 D, M", |a| a.to_bits() as i32 as f32),
        ("vcvt.f32.u32 D, M", |a| a.to_bits() as f32),
        ("vcvt.f32.u32 D, M, #7", |a| a.to_bits() as f32 / 128.0),
        ("vrintn.f32 D, M", |a| a.round_ties_even()),
        ("vrintm.f32 D, M", |a| a.floor()),
    ] {
        for (d, m) in [(D(4), D(17)), (Q(1), Q(10))] {
            l.add(text.replace('D', &d.name()).replace('M', &m.name()), move |s| {
                let v: Vec<_> = floats(s, m).into_iter().map(f).collect();
                put_floats(s, d, &v);
            });
        }
    }
    for (d, n) in [(D(8), D(21)), (Q(8), Q(3))] {
        l.add(format!("vmul.f32 {}, {}, d7[1]", d.name(), n.name()), move |s| {
            let b = floats(s, D(7))[1];
            put_floats(s, d, &floats(s, n).into_iter().map(|a| a * b).collect::<Vec<_>>());
        });
        l.add(format!("vmla.f32 {}, {}, d12[0]", d.name(), n.name()), move |s| {
            let b = floats(s, D(12))[0];
            put_floats(s, d, &floats(s, d).into_iter().zip(floats(s, n)).map(|(d, a)| d + a * b).collect::<Vec<_>>());
        });
    }
    l.add("vpadd.f32 d3, d4, d21".into(), |s| {
        let (a, b) = (floats(s, D(4)), floats(s, D(21)));
        put_floats(s, D(3), &[a[0] + a[1], b[0] + b[1]]);
    });
    // Single numbers, in places that are not at the start of anything.
    let single = |s: &State, n: usize| f32::from_le_bytes(s.v[n * 4..][..4].try_into().unwrap());
    let set = |s: &mut State, n: usize, v: f32| s.v[n * 4..][..4].copy_from_slice(&v.to_le_bytes());
    for (name, f) in [
        ("vnmla", (|d, a, b| -(a * b) - d) as fn(f32, f32, f32) -> f32),
        ("vnmls", |d, a, b| a * b - d),
        ("vfnma", |d, a, b| fused(-a, b, -d)),
        ("vfnms", |d, a, b| fused(a, b, -d)),
        ("vfma", |d, a, b| fused(a, b, d)),
        ("vnmul", |_, a, b| -(a * b)),
        ("vmaxnm", |_, a, b| a.max(b)),
        ("vminnm", |_, a, b| a.min(b)),
        ("vdiv", |_, a, b| if a == 0.0 && b == 0.0 { f32::NAN } else { a / b }),
    ] {
        for (d, n, m) in [(3, 9, 30), (8, 21, 4)] {
            l.add(format!("{name}.f32 s{d}, s{n}, s{m}"), move |s| set(s, d, f(single(s, d), single(s, n), single(s, m))));
        }
    }
    for (name, cond) in [("vseleq", 4), ("vselgt", 1), ("vselge", 2), ("vselvs", 3)] {
        l.add(format!("{name}.f32 s5, s6, s19"), move |s| {
            let [n, z, _, v] = [3, 2, 1, 0].map(|i| s.flags >> i & 1 != 0);
            let holds = [n == v && !z, n == v, v, z][cond - 1];
            let from = if holds { 6 } else { 19 };
            let v = single(s, from);
            set(s, 5, v);
        });
    }
    l.add("vcvt.s32.f32 s7, s7, #8".into(), move |s| {
        let v = (single(s, 7) * 256.0) as i32;
        s.v[28..32].copy_from_slice(&v.to_le_bytes());
    });
    l.add("vcvt.f32.s16 s9, s9, #3".into(), move |s| {
        let v = i16::from_le_bytes(s.v[36..38].try_into().unwrap());
        set(s, 9, v as f32 / 8.0);
    });
    l.add("vcvta.s32.f32 s2, s11".into(), move |s| {
        let v = single(s, 11).round() as i32;
        s.v[8..12].copy_from_slice(&v.to_le_bytes());
    });
    l.add("vcvtr.s32.f32 s2, s11".into(), move |s| {
        let v = single(s, 11).round_ties_even() as i32;
        s.v[8..12].copy_from_slice(&v.to_le_bytes());
    });
    l.add("vrintz.f32 s2, s11".into(), move |s| set(s, 2, single(s, 11).trunc()));
    l.add("vmov r2, r3, d21".into(), |s| {
        for i in 0..2 {
            s.r[2 + i] = u32::from_le_bytes(s.v[21 * 8 + i * 4..][..4].try_into().unwrap());
        }
    });
    l.add("vmov d10, r8, r1".into(), |s| {
        let v = s.r[8] as u64 | (s.r[1] as u64) << 32;
        s.v[80..88].copy_from_slice(&v.to_le_bytes());
    });
    l.add("vmov s7, s8, r8, r1".into(), |s| {
        let v = s.r[8] as u64 | (s.r[1] as u64) << 32;
        s.v[28..36].copy_from_slice(&v.to_le_bytes());
    });
}

/// How much is added to register 0, or that register 2 is.
#[derive(Clone, Copy)]
enum After { Nothing, Bytes, Register }

fn memory(l: &mut List) {
    const AT: usize = 64;
    let forms = [(After::Nothing, ""), (After::Bytes, "!"), (After::Register, ", r2")];
    for (bits, (after, suffix)) in [8usize, 16, 32].into_iter().flat_map(|b| forms.map(|f| (b, f))) {
        let size = bits / 8;
        for parts in 1..=4usize {
            for (first, step) in [(2usize, 1usize), (17, 1), (4, 2), (19, 2)] {
                if parts == 1 && step == 2 {
                    continue;
                }
                let regs: Vec<usize> = (0..parts).map(|i| first + i * step).collect();
                let list = |lane: &str| regs.iter().map(|r| format!("d{r}{lane}")).collect::<Vec<_>>().join(", ");
                let done = move |s: &mut State, bytes: usize| match after {
                    After::Nothing => {}
                    After::Bytes => s.r[0] += bytes as u32,
                    After::Register => s.r[0] = s.r[0].wrapping_add(s.r[2]),
                };
                for load in [true, false] {
                    let name = format!("{}{parts}.{bits}", if load { "vld" } else { "vst" });
                    let all = regs.clone();
                    l.add(format!("{name} {{{}}}, [r0]{suffix}", list("")), move |s| {
                        for i in 0..8 / size {
                            for (p, &r) in all.iter().enumerate() {
                                let (reg, at) = (r * 8 + i * size, AT + (i * parts + p) * size);
                                for b in 0..size {
                                    if load { s.v[reg + b] = s.mem[at + b] } else { s.mem[at + b] = s.v[reg + b] }
                                }
                            }
                        }
                        done(s, parts * 8);
                    });
                    if bits == 8 && step == 2 {
                        continue;
                    }
                    let (all, lane) = (regs.clone(), 8 / size - 1);
                    l.add(format!("{name} {{{}}}, [r0]{suffix}", list(&format!("[{lane}]"))), move |s| {
                        for (p, &r) in all.iter().enumerate() {
                            for b in 0..size {
                                let (reg, at) = (r * 8 + lane * size + b, AT + p * size + b);
                                if load { s.v[reg] = s.mem[at] } else { s.mem[at] = s.v[reg] }
                            }
                        }
                        done(s, parts * size);
                    });
                }
                let all = regs.clone();
                l.add(format!("vld{parts}.{bits} {{{}}}, [r0]{suffix}", list("[]")), move |s| {
                    for (p, &r) in all.iter().enumerate() {
                        for b in 0..8 {
                            s.v[r * 8 + b] = s.mem[AT + p * size + b % size];
                        }
                    }
                    done(s, parts * size);
                });
            }
        }
    }
    for (first, count) in [(2usize, 4usize), (5, 3), (17, 2), (30, 1)] {
        let list = (0..count).map(|i| format!("d{}", first + i)).collect::<Vec<_>>().join(", ");
        for load in [true, false] {
            for (name, down) in [("vld1.64", false), (if load { "vldmia" } else { "vstmia" }, false), (if load { "vldmdb" } else { "vstmdb" }, true)] {
                let text = if name == "vld1.64" {
                    format!("{}1.64 {{{list}}}, [r0]!", if load { "vld" } else { "vst" })
                } else {
                    format!("{name} r0!, {{{list}}}")
                };
                l.add(text, move |s| {
                    let bytes = count * 8;
                    let at = if down { AT - bytes } else { AT };
                    for b in 0..bytes {
                        if load { s.v[first * 8 + b] = s.mem[at + b] } else { s.mem[at + b] = s.v[first * 8 + b] }
                    }
                    s.r[0] = if down { s.r[0] - bytes as u32 } else { s.r[0] + bytes as u32 };
                });
            }
        }
    }
    for (first, count) in [(1usize, 7usize), (8, 4), (19, 3)] {
        l.add(format!("vldmia r0, {{s{first}-s{}}}", first + count - 1), move |s| {
            let data = s.mem[AT..AT + count * 4].to_vec();
            s.v[first * 4..][..count * 4].copy_from_slice(&data);
        });
    }
    l.add("vstr s13, [r0, #-12]".into(), |s| {
        let v = s.v[52..56].to_vec();
        s.mem[AT - 12..AT - 8].copy_from_slice(&v);
    });
    l.add("vldr d13, [r0, #40]".into(), |s| {
        let v = s.mem[AT + 40..AT + 48].to_vec();
        s.v[104..112].copy_from_slice(&v);
    });
    usual_memory(l);
}

fn usual_memory(l: &mut List) {
    const AT: usize = 64;
    let word = |s: &State, at: usize| u32::from_le_bytes(s.mem[at..at + 4].try_into().unwrap());
    let set = |s: &mut State, at: usize, v: u32| s.mem[at..at + 4].copy_from_slice(&v.to_le_bytes());
    for (text, offset, after) in [
        ("[r0]", 0i32, 0i32),
        ("[r0, #12]", 12, 0),
        ("[r0, #-20]", -20, 0),
        ("[r0, #16]!", 16, 16),
        ("[r0, #-16]!", -16, -16),
        ("[r0], #24", 0, 24),
        ("[r0], #-4", 0, -4),
    ] {
        let at = (AT as i32 + offset) as usize;
        let moved = move |s: &mut State| s.r[0] = s.r[0].wrapping_add(after as u32);
        l.add(format!("ldr r5, {text}"), move |s| { s.r[5] = word(s, at); moved(s) });
        l.add(format!("str r5, {text}"), move |s| { set(s, at, s.r[5]); moved(s) });
        l.add(format!("ldrb r5, {text}"), move |s| { s.r[5] = s.mem[at] as u32; moved(s) });
        l.add(format!("strb r5, {text}"), move |s| { s.mem[at] = s.r[5] as u8; moved(s) });
        l.add(format!("ldrsb r5, {text}"), move |s| { s.r[5] = s.mem[at] as i8 as u32; moved(s) });
        l.add(format!("ldrh r5, {text}"), move |s| { s.r[5] = word(s, at) & 0xffff; moved(s) });
        l.add(format!("ldrsh r5, {text}"), move |s| { s.r[5] = word(s, at) as i16 as u32; moved(s) });
        l.add(format!("strh r5, {text}"), move |s| { set(s, at, word(s, at) & !0xffff | s.r[5] & 0xffff); moved(s) });
        l.add(format!("ldrd r6, r7, {text}"), move |s| { (s.r[6], s.r[7]) = (word(s, at), word(s, at + 4)); moved(s) });
        l.add(format!("strd r6, r7, {text}"), move |s| { set(s, at, s.r[6]); set(s, at + 4, s.r[7]); moved(s) });
    }
    l.add("ldr r5, [r0, r3, lsl #2]".into(), move |s| s.r[5] = word(s, AT + s.r[3] as usize * 4));
    l.add("strh r5, [r0, r3]".into(), move |s| {
        let at = AT + s.r[3] as usize;
        set(s, at, word(s, at) & !0xffff | s.r[5] & 0xffff);
    });
    for (name, start) in [("ia", 0i32), ("db", -16)] {
        for back in [false, true] {
            let bang = if back { "!" } else { "" };
            let after = if !back { 0 } else if start == 0 { 16i32 } else { -16 };
            let at = (AT as i32 + start) as usize;
            let list = [4usize, 6, 7, 11];
            l.add(format!("ldm{name} r0{bang}, {{r4, r6, r7, r11}}"), move |s| {
                for (i, r) in list.into_iter().enumerate() {
                    s.r[r] = word(s, at + i * 4);
                }
                s.r[0] = s.r[0].wrapping_add(after as u32);
            });
            l.add(format!("stm{name} r0{bang}, {{r4, r6, r7, r11}}"), move |s| {
                for (i, r) in list.into_iter().enumerate() {
                    set(s, at + i * 4, s.r[r]);
                }
                s.r[0] = s.r[0].wrapping_add(after as u32);
            });
        }
    }
    l.add("ldmia r0, {r0, r1, r5}".into(), move |s| {
        for (i, r) in [0, 1, 5].into_iter().enumerate() {
            s.r[r] = word(s, AT + i * 4);
        }
    });
}

/// Usual registers, without flags.
fn numbers(l: &mut List) {
    let mut add = |text: &str, f: fn(&[u32; 15]) -> u32| {
        l.add(text.into(), move |s| s.r[1] = f(&s.r));
    };
    fn b(v: u32) -> i64 { v as i16 as i64 }
    fn t(v: u32) -> i64 { (v >> 16) as i16 as i64 }
    fn i(v: u32) -> i64 { v as i32 as i64 }
    add("smlad r1, r4, r5, r6", |r| (b(r[4]) * b(r[5]) + t(r[4]) * t(r[5]) + i(r[6])) as u32);
    add("smladx r1, r4, r5, r6", |r| (b(r[4]) * t(r[5]) + t(r[4]) * b(r[5]) + i(r[6])) as u32);
    add("smlsd r1, r4, r5, r6", |r| (b(r[4]) * b(r[5]) - t(r[4]) * t(r[5]) + i(r[6])) as u32);
    add("smuad r1, r4, r5", |r| (b(r[4]) * b(r[5]) + t(r[4]) * t(r[5])) as u32);
    add("smusdx r1, r4, r5", |r| (b(r[4]) * t(r[5]) - t(r[4]) * b(r[5])) as u32);
    add("smlabb r1, r4, r5, r6", |r| (b(r[4]) * b(r[5]) + i(r[6])) as u32);
    add("smlabt r1, r4, r5, r6", |r| (b(r[4]) * t(r[5]) + i(r[6])) as u32);
    add("smlatb r1, r4, r5, r6", |r| (t(r[4]) * b(r[5]) + i(r[6])) as u32);
    add("smultt r1, r4, r5", |r| (t(r[4]) * t(r[5])) as u32);
    add("smulwb r1, r4, r5", |r| ((i(r[4]) * b(r[5])) >> 16) as u32);
    add("smlawt r1, r4, r5, r6", |r| (((i(r[4]) * t(r[5])) >> 16) + i(r[6])) as u32);
    add("smmul r1, r4, r5", |r| ((i(r[4]) * i(r[5])) >> 32) as u32);
    add("smmulr r1, r4, r5", |r| ((i(r[4]) * i(r[5]) + (1 << 31)) >> 32) as u32);
    add("smmla r1, r4, r5, r6", |r| ((i(r[4]) * i(r[5])).wrapping_add(i(r[6]) << 32) >> 32) as u32);
    add("smmls r1, r4, r5, r6", |r| ((i(r[6]) << 32).wrapping_sub(i(r[4]) * i(r[5])) >> 32) as u32);
    add("mla r1, r4, r5, r6", |r| (i(r[4]) * i(r[5])) as u32 + r[6]);
    add("mls r1, r4, r5, r6", |r| r[6].wrapping_sub(r[4].wrapping_mul(r[5])));
    add("sdiv r1, r4, r5", |r| if r[5] == 0 { 0 } else { (r[4] as i32).wrapping_div(r[5] as i32) as u32 });
    add("udiv r1, r4, r5", |r| r[4].checked_div(r[5]).unwrap_or(0));
    add("ssat r1, #9, r4", |r| (r[4] as i32).clamp(-256, 255) as u32);
    add("ssat r1, #17, r4, asr #3", |r| (r[4] as i32 >> 3).clamp(-65536, 65535) as u32);
    add("usat r1, #11, r4, lsl #2", |r| (((r[4] << 2) as i32).clamp(0, 2047)) as u32);
    add("usat r1, #0, r4", |_| 0);
    add("ssat16 r1, #5, r4", |r| (t(r[4]).clamp(-16, 15) as u32) << 16 | b(r[4]).clamp(-16, 15) as u32 & 0xffff);
    add("usat16 r1, #7, r4", |r| (t(r[4]).clamp(0, 127) as u32) << 16 | b(r[4]).clamp(0, 127) as u32);
    add("qadd r1, r4, r5", |r| (r[4] as i32).saturating_add(r[5] as i32) as u32);
    add("qsub r1, r4, r5", |r| (r[4] as i32).saturating_sub(r[5] as i32) as u32);
    add("qdadd r1, r4, r5", |r| (r[4] as i32).saturating_add((r[5] as i32).saturating_mul(2)) as u32);
    add("qdsub r1, r4, r5", |r| (r[4] as i32).saturating_sub((r[5] as i32).saturating_mul(2)) as u32);
    add("usad8 r1, r4, r5", |r| (0..4).map(|i| ((r[4] >> (i * 8)) as u8).abs_diff((r[5] >> (i * 8)) as u8) as u32).sum());
    add("sxtab r1, r4, r5, ror #8", |r| r[4].wrapping_add((r[5] >> 8) as i8 as u32));
    add("uxtah r1, r4, r5, ror #24", |r| r[4].wrapping_add(r[5].rotate_right(24) & 0xffff));
    add("uxtb16 r1, r4, ror #8", |r| r[4] >> 8 & 0xff_00ff);
    add("sxtb16 r1, r4", |r| (r[4] as i8 as u16 as u32) | ((r[4] >> 16) as i8 as u16 as u32) << 16);
    add("uxtab16 r1, r4, r5", |r| {
        (r[4].wrapping_add(r[5] & 0xff) & 0xffff) | ((r[4] >> 16).wrapping_add(r[5] >> 16 & 0xff) << 16)
    });
    add("pkhbt r1, r4, r5, lsl #7", |r| r[4] & 0xffff | r[5] << 7 & 0xffff_0000);
    add("pkhtb r1, r4, r5, asr #9", |r| r[4] & 0xffff_0000 | (r[5] as i32 >> 9) as u32 & 0xffff);
    add("rbit r1, r4", |r| r[4].reverse_bits());
    add("rev16 r1, r4", |r| r[4].swap_bytes().rotate_left(16));
    add("revsh r1, r4", |r| (r[4] as u16).swap_bytes() as i16 as u32);
    add("bfi r1, r4, #5, #13", |r| r[1] & !(0x1fff << 5) | (r[4] & 0x1fff) << 5);
    add("bfc r1, #3, #20", |r| r[1] & !(0xf_ffff << 3));
    add("ubfx r1, r4, #7, #9", |r| r[4] >> 7 & 0x1ff);
    add("sbfx r1, r4, #20, #12", |r| (r[4] as i32 >> 20) as u32);
    add("movt r1, #0xabcd", |r| r[1] & 0xffff | 0xabcd_0000);
    add("mvn r1, r4, lsl #4", |r| !(r[4] << 4));
    add("add r1, r4, #0xff000", |r| r[4].wrapping_add(0xff000));
    add("sub r1, r4, r5, asr #32", |r| r[4].wrapping_sub((r[5] as i32 >> 31) as u32));
    add("eor r1, r4, r5, ror #11", |r| r[4] ^ r[5].rotate_right(11));
    add("bic r1, r4, #0xff000000", |r| r[4] & 0xff_ffff);
    add("lsl r1, r4, r5", |r| r[4].checked_shl(r[5] & 0xff).unwrap_or(0));
    add("lsr r1, r4, r5", |r| r[4].checked_shr(r[5] & 0xff).unwrap_or(0));
    add("asr r1, r4, r5", |r| (r[4] as i32 >> (r[5] & 0xff).min(31)) as u32);
    add("ror r1, r4, r5", |r| r[4].rotate_right(r[5] & 31));
    let pair = |s: &State| s.r[6] as u64 | (s.r[7] as u64) << 32;
    let mut long = |text: &str, f: fn(&[u32; 15], u64) -> u64| {
        l.add(text.into(), move |s| {
            let v = f(&s.r, pair(s));
            (s.r[6], s.r[7]) = (v as u32, (v >> 32) as u32);
        });
    };
    long("umull r6, r7, r4, r5", |r, _| r[4] as u64 * r[5] as u64);
    long("smull r6, r7, r4, r5", |r, _| (i(r[4]) * i(r[5])) as u64);
    long("umlal r6, r7, r4, r5", |r, v| v.wrapping_add(r[4] as u64 * r[5] as u64));
    long("smlal r6, r7, r4, r5", |r, v| v.wrapping_add((i(r[4]) * i(r[5])) as u64));
    long("umaal r6, r7, r4, r5", |r, v| r[4] as u64 * r[5] as u64 + (v as u32 as u64) + (v >> 32));
    long("smlalbt r6, r7, r4, r5", |r, v| v.wrapping_add((b(r[4]) * t(r[5])) as u64));
    long("smlald r6, r7, r4, r5", |r, v| v.wrapping_add((b(r[4]) * b(r[5]) + t(r[4]) * t(r[5])) as u64));
    long("smlsldx r6, r7, r4, r5", |r, v| v.wrapping_add((b(r[4]) * t(r[5]) - t(r[4]) * b(r[5])) as u64));
}

/// What sets flags: the result, or `None` if it is only compared, with the carry and the overflow if they change.
type Flagged = fn(&[u32; 15], bool) -> (Option<u32>, u32, Option<bool>, Option<bool>);

fn sum(a: u32, b: u32, carry: bool) -> (Option<u32>, u32, Option<bool>, Option<bool>) {
    let (wide, signed) = (a as u64 + b as u64 + carry as u64, a as i32 as i64 + b as i32 as i64 + carry as i64);
    let v = wide as u32;
    (Some(v), v, Some(wide >> 32 != 0), Some(v as i32 as i64 != signed))
}

fn flags(l: &mut List) {
    let mut add = |text: &str, f: Flagged| {
        l.add(text.into(), move |s| {
            let (out, v, c, over) = f(&s.r, s.flags & 2 != 0);
            if let Some(out) = out {
                s.r[1] = out;
            }
            let (c, over) = (c.unwrap_or(s.flags & 2 != 0), over.unwrap_or(s.flags & 1 != 0));
            s.flags = (v >> 31) << 3 | ((v == 0) as u32) << 2 | (c as u32) << 1 | over as u32;
        });
    };
    fn only(all: (Option<u32>, u32, Option<bool>, Option<bool>)) -> (Option<u32>, u32, Option<bool>, Option<bool>) {
        (None, all.1, all.2, all.3)
    }
    fn logic(v: u32, c: Option<bool>) -> (Option<u32>, u32, Option<bool>, Option<bool>) {
        (Some(v), v, c, None)
    }
    fn bit(v: u32, at: u32) -> Option<bool> {
        Some(v >> at & 1 != 0)
    }
    add("adds r1, r4, r5", |r, _| sum(r[4], r[5], false));
    add("subs r1, r4, r5", |r, _| sum(r[4], !r[5], true));
    add("rsbs r1, r4, r5", |r, _| sum(r[5], !r[4], true));
    add("rsbs r1, r4, #0", |r, _| sum(0, !r[4], true));
    add("adcs r1, r4, r5", |r, c| sum(r[4], r[5], c));
    add("sbcs r1, r4, r5", |r, c| sum(r[4], !r[5], c));
    add("adds r1, r4, r5, lsl #3", |r, _| sum(r[4], r[5] << 3, false));
    add("subs r1, r4, r5, ror #3", |r, _| sum(r[4], !r[5].rotate_right(3), true));
    add("cmp r4, r5", |r, _| only(sum(r[4], !r[5], true)));
    add("cmn r4, r5", |r, _| only(sum(r[4], r[5], false)));
    add("cmp r4, #0xff000", |r, _| only(sum(r[4], !0xff000, true)));
    add("adds r1, r4, #1", |r, _| sum(r[4], 1, false));
    add("movs r1, r4", |r, _| logic(r[4], None));
    add("movs r1, #0", |_, _| logic(0, None));
    add("movs r1, r4, lsl #5", |r, _| logic(r[4] << 5, bit(r[4], 27)));
    add("movs r1, r4, lsr #32", |r, _| logic(0, bit(r[4], 31)));
    add("movs r1, r4, asr #7", |r, _| logic((r[4] as i32 >> 7) as u32, bit(r[4], 6)));
    add("movs r1, r4, rrx", |r, c| logic(r[4] >> 1 | (c as u32) << 31, bit(r[4], 0)));
    add("ands r1, r4, r5", |r, _| logic(r[4] & r[5], None));
    add("ands r1, r4, r5, ror #9", |r, _| logic(r[4] & r[5].rotate_right(9), bit(r[5], 8)));
    add("ands r1, r4, #0xff000000", |r, _| logic(r[4] & 0xff00_0000, Some(true)));
    add("bics r1, r4, r5", |r, _| logic(r[4] & !r[5], None));
    add("orrs r1, r4, r5, lsr #1", |r, _| logic(r[4] | r[5] >> 1, bit(r[5], 0)));
    add("eors r1, r4, r5", |r, _| logic(r[4] ^ r[5], None));
    add("mvns r1, r4", |r, _| logic(!r[4], None));
    add("tst r4, r5, lsl #1", |r, _| only(logic(r[4] & r[5] << 1, bit(r[5], 31))));
    add("teq r4, r5", |r, _| only(logic(r[4] ^ r[5], None)));
    fn by(r: &[u32; 15]) -> u32 {
        r[5] & 0xff
    }
    add("lsls r1, r4, r5", |r, c| match by(r) {
        0 => logic(r[4], Some(c)),
        n @ 1..32 => logic(r[4] << n, bit(r[4], 32 - n)),
        n => logic(0, Some(n == 32 && r[4] & 1 != 0)),
    });
    add("lsrs r1, r4, r5", |r, c| match by(r) {
        0 => logic(r[4], Some(c)),
        n @ 1..32 => logic(r[4] >> n, bit(r[4], n - 1)),
        n => logic(0, Some(n == 32 && r[4] >> 31 != 0)),
    });
    add("asrs r1, r4, r5", |r, c| match by(r) {
        0 => logic(r[4], Some(c)),
        n @ 1..32 => logic((r[4] as i32 >> n) as u32, bit(r[4], n - 1)),
        _ => logic((r[4] as i32 >> 31) as u32, bit(r[4], 31)),
    });
    add("rors r1, r4, r5", |r, c| match by(r) {
        0 => logic(r[4], Some(c)),
        n => logic(r[4].rotate_right(n & 31), bit(r[4].rotate_right(n & 31), 31)),
    });
    add("muls r1, r4, r1", |r, _| logic(r[4].wrapping_mul(r[1]), None));
}

fn list() -> Vec<Check> {
    let mut l = List(Vec::new());
    numbers(&mut l);
    flags(&mut l);
    vectors(&mut l);
    other_vectors(&mut l);
    reals(&mut l);
    memory(&mut l);
    l.0
}

/// Whether there is only one of the two forms.
fn only_arm(text: &str) -> bool {
    // Thumb has no register offsets with a shift by a register, no shifts like these, and shorter offsets.
    ["ldrd", "strd"].iter().any(|n| text.starts_with(n)) && text.contains("#-4")
}

#[test]
#[ignore = "only for tools/assemble32.sh"]
fn write_the_instructions() {
    let path = std::env::var("RENEGADE_CHECKS").unwrap();
    let mut text = String::from(".syntax unified\n.cpu cortex-a57\n.fpu crypto-neon-fp-armv8\n.section .start,\"ax\"\n");
    for mode in [".arm", ".thumb"] {
        text += &format!("{mode}\n");
        for check in list() {
            let line = if mode == ".thumb" && only_arm(&check.text) { "nop" } else { &check.text };
            text += &format!("{line}\nbx lr\n.balign {SLOT}\n");
        }
    }
    std::fs::write(path, text).unwrap();
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn word(&mut self) -> u32 {
        let r = (self.next() >> 32) as u32;
        match self.next() >> 61 {
            0 => [0, 1, u32::MAX, 0x8000_0000, 0x7fff_ffff, 0x8000_8000, 0x7fff_7fff, 0x8080_8080][r as usize % 8],
            1 => r >> (r & 31),
            _ => r,
        }
    }

    fn state(&mut self, is_real: bool, is_table: bool, is_memory: bool) -> State {
        let mut r: [u32; 15] = std::array::from_fn(|_| self.word());
        // Shifts are mostly short ones.
        if self.next() & 1 << 40 != 0 {
            r[5] = r[5] & !0xff | r[5] % 40;
        }
        if is_memory {
            r[0] = DATA + 64;
            r[3] %= 16;
        }
        (r[13], r[14]) = (DATA, END);
        let mut v = [0; 256];
        for lane in v.chunks_mut(4) {
            let value = if is_real {
                let n = self.word() as i32 >> (self.next() >> 59);
                (n as f32 / [1.0, 2.0, 16.0, 4096.0][(self.next() >> 62) as usize]).to_bits()
            } else if is_table {
                self.word() & 0x3f3f_3f3f
            } else {
                self.word()
            };
            lane.copy_from_slice(&value.to_le_bytes());
        }
        let mem = (0..MEMORY / 4).flat_map(|_| self.word().to_le_bytes()).collect();
        State { r, v, flags: (self.next() >> 60) as u32, mem }
    }
}

fn load(s: &State, mem: &Memory, at: u32) -> Cpu {
    for (i, chunk) in s.mem.chunks(16).enumerate() {
        mem.write::<16>(DATA as u64 + i as u64 * 16, chunk.try_into().unwrap()).unwrap();
    }
    let mut cpu = Cpu::new(|| 0);
    cpu.is_32 = true;
    cpu.pc = arm32::place(at);
    cpu.flags = Flags::from_nzcv(s.flags);
    for (x, &r) in cpu.x.iter_mut().zip(&s.r) {
        *x = r as u64;
    }
    for (v, chunk) in cpu.v.iter_mut().zip(s.v.chunks(16)) {
        *v = u128::from_le_bytes(chunk.try_into().unwrap());
    }
    cpu
}

fn store(cpu: &Cpu, mem: &Memory) -> State {
    let mut v = [0; 256];
    for (chunk, lane) in v.chunks_mut(16).zip(&cpu.v) {
        chunk.copy_from_slice(&lane.to_le_bytes());
    }
    let bytes = (0..MEMORY as u64 / 16).flat_map(|i| mem.read::<16>(DATA as u64 + i * 16).unwrap()).collect();
    assert!(cpu.x[..15].iter().all(|x| x >> 32 == 0), "registers have 32 bits");
    State { r: std::array::from_fn(|i| cpu.x[i] as u32), v, flags: cpu.flags.nzcv(), mem: bytes }
}

/// What differs, in few words.
fn difference(before: &State, got: &State, expected: &State) -> String {
    let mut text = String::new();
    for i in 0..15 {
        if got.r[i] != expected.r[i] {
            text += &format!(" r{i} = {:x} not {:x};", got.r[i], expected.r[i]);
        }
    }
    for i in 0..32 {
        let of = |s: &State| u64::from_le_bytes(s.v[i * 8..][..8].try_into().unwrap());
        if of(got) != of(expected) {
            text += &format!(" d{i} = {:x} not {:x}, was {:x};", of(got), of(expected), of(before));
        }
    }
    if got.flags != expected.flags {
        text += &format!(" flags {:04b} not {:04b}, were {:04b};", got.flags, expected.flags, before.flags);
    }
    if got.mem != expected.mem {
        text += " memory;";
    }
    text
}

#[test]
fn single_instructions_do_what_they_should() {
    let code = include_bytes!("guest32/checks.bin");
    let checks = list();
    assert!(code.len() > (checks.len() * 2 - 1) * SLOT, "tools/assemble32.sh has to run again");
    let mem = Memory::new();
    mem.map(CODE as u64, (code.len() as u64).next_multiple_of(0x1000), Perm::RX, 0).unwrap();
    mem.write_forced(CODE as u64, code).unwrap();
    mem.map(DATA as u64, 0x1000, Perm::RW, 0).unwrap();
    let (mut jit, mut random, mut wrong) = (Jit::new().unwrap(), Random(7), Vec::new());
    for (i, check) in checks.iter().enumerate() {
        let is_real = check.text.contains(".f32") && !check.text.contains("f32.s") && !check.text.contains("f32.u");
        let is_memory = check.text.contains("r0");
        for is_thumb in [false, true] {
            if is_thumb && only_arm(&check.text) {
                continue;
            }
            let at = CODE + ((i + if is_thumb { checks.len() } else { 0 }) * SLOT) as u32 | is_thumb as u32;
            'rounds: for _ in 0..40 {
                let before = random.state(is_real, check.text.starts_with("vtb"), is_memory);
                let mut expected = before.clone();
                (check.model)(&mut expected);
                for engine in ["interpreter", "JIT"] {
                    let mut cpu = load(&before, &mem, at);
                    let stop = if engine == "JIT" { jit.run(&mut cpu, &mem, 500) } else { interp::run(&mut cpu, &mem, 500) };
                    let ended = matches!(stop, Some(Stop::Fault(_))) && cpu.guest_pc() == END as u64;
                    let got = store(&cpu, &mem);
                    if !ended || got != expected {
                        let what = if ended { difference(&before, &got, &expected) } else { format!(" stopped: {stop:x?}") };
                        wrong.push(format!("{} (Thumb {is_thumb}, {engine}):{what}", check.text));
                        break 'rounds;
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {} are wrong:\n{}", wrong.len(), checks.len() * 2, wrong.join("\n"));
}
