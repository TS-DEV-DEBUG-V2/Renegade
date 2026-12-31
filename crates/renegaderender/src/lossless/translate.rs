// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/lossless/translate.rs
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

//! Writes a compiled shader as WGSL. Registers hold bits, as they have no kinds in the original.

use std::fmt::Write;

use super::code::{read, Instruction, Needs, Operand, Place};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Float,
    Int,
    Bits,
}

impl Kind {
    fn name(self, count: usize) -> String {
        let one = match self {
            Kind::Float => "f32",
            Kind::Int => "i32",
            Kind::Bits => "u32",
        };
        if count == 1 { one.into() } else { format!("vec{count}<{one}>") }
    }
}

use Kind::{Bits, Float, Int};

const PARTS: [char; 4] = ['x', 'y', 'z', 'w'];

fn literal(bits: u32, kind: Kind) -> String {
    match kind {
        Bits => format!("{bits}u"),
        Int if bits == 1 << 31 => "bitcast<i32>(2147483648u)".into(),
        Int => format!("i32({})", bits as i32),
        Float if f32::from_bits(bits).is_finite() => format!("f32({:?})", f32::from_bits(bits)),
        Float => format!("bitcast<f32>({bits}u)"),
    }
}

/// These parts of a value.
fn value(from: &Operand, parts: &[usize], kind: Kind) -> Option<String> {
    let count = parts.len();
    let own = parts.iter().map(|&p| from.parts[p] as usize);
    let name = kind.name(count);
    let swizzle: String = own.clone().map(|p| PARTS[p]).collect();
    // The numbers of runs have only three parts.
    let short: String = own.clone().map(|p| PARTS[p.min(2)]).collect();
    let text = match from.place {
        Place::Literal(bits) => {
            let all: Vec<_> = own.map(|p| literal(bits[p], kind)).collect();
            if count == 1 { all.concat() } else { format!("{name}({})", all.join(", ")) }
        }
        Place::Temp(at) if kind == Bits => format!("r{at}.{swizzle}"),
        Place::Temp(at) => format!("bitcast<{name}>(r{at}.{swizzle})"),
        Place::Constant(at) => format!("bitcast<{name}>(constants[{at}].{swizzle})"),
        Place::Run => format!("bitcast<{name}>(run.{short})"),
        Place::InGroup => format!("bitcast<{name}>(in_group.{short})"),
        _ => return None,
    };
    let text = if from.is_absolute { format!("abs({text})") } else { text };
    Some(match (from.is_negative, kind) {
        (false, _) => text,
        (true, Bits) => format!("(~{text} + 1u)"),
        (true, _) => format!("(-{text})"),
    })
}

fn written(to: &Operand) -> Vec<usize> {
    (0..4).filter(|i| to.mask >> i & 1 != 0).collect()
}

/// Puts a value with as many parts as the place takes into it.
fn put(to: &Operand, text: &str, kind: Kind) -> Option<String> {
    let at = match to.place {
        Place::Nothing => return Some(String::new()),
        Place::Temp(at) => at,
        _ => return None,
    };
    let parts = written(to);
    let bits = if kind == Bits { text.into() } else { format!("bitcast<{}>({text})", Bits.name(parts.len())) };
    Some(match parts[..] {
        [] => String::new(),
        [_, _, _, _] => format!("r{at} = {bits};"),
        [one] => format!("r{at}.{} = {bits};", PARTS[one]),
        _ => {
            let each: String = parts.iter().enumerate().map(|(i, &p)| format!(" r{at}.{} = v.{};", PARTS[p], PARTS[i])).collect();
            format!("{{ let v = {bits};{each} }}")
        }
    })
}

fn line(one: &Instruction, needs: &Needs) -> Option<String> {
    let o = |i: usize| one.operands.get(i);
    let to = || o(0);
    let parts = || to().map(written);
    // Most instructions do the same with each part.
    let each = |kind: Kind, result: Kind, make: &dyn Fn(&[String]) -> String| {
        let parts = parts()?;
        let from: Option<Vec<_>> = one.operands[1..].iter().map(|from| value(from, &parts, kind)).collect();
        let mut text = make(&from?);
        if one.word >> 13 & 1 != 0 && result == Float {
            text = format!("saturate({text})");
        }
        put(to()?, &text, result)
    };
    let is = |sign: &'static str| {
        move |v: &[String]| format!("{sign}({}, {})", v.first().map_or("", |v| v), v.get(1).map_or("", |v| v))
    };
    let two = |sign: &'static str| move |v: &[String]| format!("({} {sign} {})", v[0], v[1]);
    let compare = |kind: Kind, sign: &'static str| {
        let count = parts()?.len();
        let (no, yes) = (vec!["0u"; count].join(", "), vec!["4294967295u"; count].join(", "));
        let name = Bits.name(count);
        each(kind, Bits, &|v| format!("select({name}({no}), {name}({yes}), {} {sign} {})", v[0], v[1]))
    };
    let dot = |count: usize| {
        let all: Vec<_> = (0..count).collect();
        let text = format!("dot({}, {})", value(o(1)?, &all, Float)?, value(o(2)?, &all, Float)?);
        let same = parts()?.len();
        put(to()?, &if same == 1 { text } else { format!("{}({text})", Float.name(same)) }, Float)
    };
    let condition = |i: usize| {
        let sign = if one.word >> 18 & 1 != 0 { "!=" } else { "==" };
        Some(format!("{} {sign} 0u", value(o(i)?, &[0], Bits)?))
    };
    let count = one.operands.len();
    // What the closures below look at has to be there.
    let least = match one.code {
        0 | 1 | 14 | 15 | 16 | 17 | 24 | 29 | 30 | 32 | 33 | 34 | 36 | 37 | 39 | 41 | 42 | 49 | 51 | 52 | 56 | 57 | 60 | 79 | 80
        | 83 | 84 | 85 | 87 => 3,
        25 | 26 | 27 | 28 | 40 | 43 | 47 | 54 | 59 | 64..=68 | 75 | 86 => 2,
        35 | 38 | 50 | 55 | 78 | 81 | 82 | 167 | 168 => 4,
        45 | 61 | 164 => 3,
        72 => 5,
        3 | 31 | 63 => 1,
        _ => 0,
    };
    if count < least {
        return None;
    }
    match one.code {
        0 => each(Float, Float, &two("+")),
        1 => each(Bits, Bits, &two("&")),
        2 => Some("break;".into()),
        3 => Some(format!("if {} {{ break; }}", condition(0)?)),
        14 => each(Float, Float, &two("/")),
        15 => dot(2),
        16 => dot(3),
        17 => dot(4),
        18 => Some("} else {".into()),
        21 | 22 => Some("}".into()),
        24 => compare(Float, "=="),
        25 => each(Float, Float, &|v| format!("exp2({})", v[0])),
        26 => each(Float, Float, &|v| format!("fract({})", v[0])),
        27 => {
            let name = Int.name(parts()?.len());
            each(Float, Int, &|v| format!("{name}({})", v[0]))
        }
        28 => {
            let name = Bits.name(parts()?.len());
            each(Float, Bits, &|v| format!("{name}({})", v[0]))
        }
        29 => compare(Float, ">="),
        30 => each(Bits, Bits, &two("+")),
        31 => Some(format!("if {} {{", condition(0)?)),
        32 => compare(Bits, "=="),
        33 => compare(Int, ">="),
        34 => compare(Int, "<"),
        35 | 82 => each(Bits, Bits, &|v| format!("({} * {} + {})", v[0], v[1], v[2])),
        36 => each(Int, Int, &is("max")),
        37 => each(Int, Int, &is("min")),
        // Only the lower half of the result.
        38 | 81 => {
            let (high, low) = (o(0)?, o(1)?);
            if high.place != Place::Nothing {
                return None;
            }
            let parts = written(low);
            put(low, &format!("({} * {})", value(o(2)?, &parts, Bits)?, value(o(3)?, &parts, Bits)?), Bits)
        }
        39 => compare(Bits, "!="),
        40 => each(Bits, Bits, &|v| format!("(~{} + 1u)", v[0])),
        41 => each(Bits, Bits, &|v| format!("({} << ({} & {}(31u)))", v[0], v[1], Bits.name(parts().map_or(1, |p| p.len())))),
        42 => {
            let parts = parts()?;
            let name = Bits.name(parts.len());
            put(to()?, &format!("({} >> ({} & {name}(31u)))", value(o(1)?, &parts, Int)?, value(o(2)?, &parts, Bits)?), Int)
        }
        43 => {
            let name = Float.name(parts()?.len());
            each(Int, Float, &|v| format!("{name}({})", v[0]))
        }
        45 => {
            let Place::Texture(texture) = o(2)?.place else { return None };
            let at = value(o(1)?, &[0, 1], Int)?;
            let level = value(o(1)?, &[3], Int)?;
            let parts: String = written(to()?).iter().map(|&p| PARTS[o(2).map_or(0, |o| o.parts[p] as usize)]).collect();
            let [x, y] = one.offset;
            put(to()?, &format!("textureLoad(texture{texture}, {at} + vec2i({x}, {y}), {level}).{parts}"), Float)
        }
        47 => each(Float, Float, &|v| format!("log2({})", v[0])),
        48 => Some("loop {".into()),
        49 => compare(Float, "<"),
        50 => each(Float, Float, &|v| format!("({} * {} + {})", v[0], v[1], v[2])),
        51 => each(Float, Float, &is("min")),
        52 => each(Float, Float, &is("max")),
        54 if one.operands[1].is_negative || one.operands[1].is_absolute || one.word >> 13 & 1 != 0 => each(Float, Float, &|v| v[0].clone()),
        54 => each(Bits, Bits, &|v| v[0].clone()),
        55 => {
            let parts = parts()?;
            let zero = format!("{}({})", Bits.name(parts.len()), vec!["0u"; parts.len()].join(", "));
            let (test, yes, no) = {
                // Only numbers have signs to change. Anything else has to keep its bits.
                let kind = if one.operands[2..].iter().any(|o| o.is_negative || o.is_absolute) { Float } else { Bits };
                let of = |i: usize| Some(match kind {
                    Bits => value(o(i)?, &parts, Bits)?,
                    _ => format!("bitcast<{}>({})", Bits.name(parts.len()), value(o(i)?, &parts, Float)?),
                });
                (value(o(1)?, &parts, Bits)?, of(2)?, of(3)?)
            };
            put(to()?, &format!("select({no}, {yes}, {test} != {zero})"), Bits)
        }
        56 => each(Float, Float, &two("*")),
        57 => compare(Float, "!="),
        // Nothing but labels for the compiler.
        58 => Some(String::new()),
        59 => each(Bits, Bits, &|v| format!("(~{})", v[0])),
        60 => each(Bits, Bits, &two("|")),
        61 => {
            let Place::Texture(texture) = o(2)?.place else { return None };
            let level = value(o(1)?, &[0], Int)?;
            let from = o(2)?;
            let size = match one.word >> 11 & 3 {
                0 => format!("bitcast<vec4u>(vec4f(vec2f(textureDimensions(texture{texture}, {level})), 0.0, 1.0))"),
                2 => format!("vec4u(textureDimensions(texture{texture}, {level}), 0u, 1u)"),
                _ => return None,
            };
            let parts: String = written(to()?).iter().map(|&p| PARTS[from.parts[p] as usize]).collect();
            put(to()?, &format!("{size}.{parts}"), Bits)
        }
        62 => Some("return;".into()),
        63 => Some(format!("if {} {{ return; }}", condition(0)?)),
        64 => each(Float, Float, &|v| format!("round({})", v[0])),
        65 => each(Float, Float, &|v| format!("floor({})", v[0])),
        66 => each(Float, Float, &|v| format!("ceil({})", v[0])),
        67 => each(Float, Float, &|v| format!("trunc({})", v[0])),
        68 => each(Float, Float, &|v| format!("inverseSqrt({})", v[0])),
        72 => {
            let (Place::Texture(texture), Place::Sampler(sampler)) = (o(2)?.place, o(3)?.place) else { return None };
            let (at, level) = (value(o(1)?, &[0, 1], Float)?, value(o(4)?, &[0], Float)?);
            let parts: String = written(to()?).iter().map(|&p| PARTS[o(2).map_or(0, |o| o.parts[p] as usize)]).collect();
            let [x, y] = one.offset;
            let offset = if one.offset == [0; 2] { String::new() } else { format!(", vec2i({x}, {y})") };
            put(to()?, &format!("textureSampleLevel(texture{texture}, sampler{sampler}, {at}, {level}{offset}).{parts}"), Float)
        }
        75 => each(Float, Float, &|v| format!("sqrt({})", v[0])),
        // The result, and what is left over. Both come from what was there before.
        78 => {
            let (a, b) = (o(0)?, o(1)?);
            let of = |to: &Operand, sign: &str| {
                let parts = written(to);
                if to.place == Place::Nothing {
                    return Some(String::new());
                }
                put(to, &format!("({} {sign} {})", value(o(2)?, &parts, Bits)?, value(o(3)?, &parts, Bits)?), Bits)
            };
            if a.place != Place::Nothing && b.place != Place::Nothing {
                return None;
            }
            Some(of(a, "/")? + &of(b, "%")?)
        }
        79 => compare(Bits, "<"),
        80 => compare(Bits, ">="),
        83 => each(Bits, Bits, &is("max")),
        84 => each(Bits, Bits, &is("min")),
        85 => each(Bits, Bits, &|v| format!("({} >> ({} & {}(31u)))", v[0], v[1], Bits.name(parts().map_or(1, |p| p.len())))),
        86 => {
            let name = Float.name(parts()?.len());
            each(Bits, Float, &|v| format!("{name}({})", v[0]))
        }
        87 => each(Bits, Bits, &two("^")),
        164 => {
            let Place::Image(image) = o(0)?.place else { return None };
            Some(format!("textureStore(image{image}, {}, {});", value(o(1)?, &[0, 1], Bits)?, value(o(2)?, &[0, 1, 2, 3], Float)?))
        }
        167 | 168 => {
            let is_write = one.code == 168;
            let (at, from) = if is_write { (1, 0) } else { (1, 3) };
            if o(from)?.place != Place::Shared {
                return None;
            }
            let start = format!("{} * {}u + {} / 4u", value(o(at)?, &[0], Bits)?, needs.shared.1, value(o(at + 1)?, &[0], Bits)?);
            if is_write {
                let mut all = String::new();
                for (i, part) in written(o(0)?).into_iter().enumerate() {
                    write!(all, "shared_words[{start} + {i}u] = {};", value(o(3)?, &[part], Bits)?).ok()?;
                }
                return Some(all);
            }
            let words: Vec<_> = written(to()?).iter().map(|&p| format!("shared_words[{start} + {}u]", o(3).map_or(0, |o| o.parts[p]))).collect();
            let name = Bits.name(words.len());
            put(to()?, &format!("{name}({})", words.join(", ")), Bits)
        }
        190 => Some("workgroupBarrier();".into()),
        _ => None,
    }
}

/// The shader, and what it needs. Textures are `16 + n`, images `32 + n`, samplers `1 + n`, and the constants 0. The error is
/// the number of the instruction that is not known.
pub fn translate(words: &[u32], format: &str) -> Result<(Needs, String), u32> {
    let (needs, all) = read(words).ok_or(u32::MAX)?;
    let mut code = String::new();
    let mut add = |text: std::fmt::Arguments| writeln!(code, "{text}").unwrap();
    if needs.constants != 0 {
        add(format_args!("@group(0) @binding(0) var<uniform> constants: array<vec4u, {}>;", needs.constants));
    }
    for i in 0..needs.samplers {
        add(format_args!("@group(0) @binding({}) var sampler{i}: sampler;", 1 + i));
    }
    for i in 0..needs.textures {
        add(format_args!("@group(0) @binding({}) var texture{i}: texture_2d<f32>;", 16 + i));
    }
    for i in 0..needs.images {
        add(format_args!("@group(0) @binding({}) var image{i}: texture_storage_2d<{}, write>;", 32 + i, format));
    }
    if needs.shared.0 != 0 {
        add(format_args!("var<workgroup> shared_words: array<u32, {}>;", needs.shared.0));
    }
    let [x, y, z] = needs.group;
    add(format_args!("@compute @workgroup_size({x}, {y}, {z})"));
    add(format_args!("fn main(@builtin(global_invocation_id) run: vec3u, @builtin(local_invocation_id) in_group: vec3u) {{"));
    for i in 0..needs.temps {
        add(format_args!("var r{i}: vec4u;"));
    }
    for one in &all {
        add(format_args!("{}", line(one, &needs).ok_or(one.code)?));
    }
    add(format_args!("}}"));
    Ok((needs, code))
}

#[test]
fn writes_what_the_instructions_say() {
    let temp = |at: u32, swizzle: u32| [0x0010_0000 | swizzle << 4 | 2, at];
    let (all, same) = (15 << 2 >> 2, 0xe4u32);
    // Two registers, eight by eight, then r0.xyzw = r1.xyzw + r1.xyzw.
    let mut words = vec![5 << 16 | 0x50, 0, 104 | 2 << 24, 2, 155 | 4 << 24, 8, 8, 1, 7 << 24];
    words.extend(temp(0, all));
    let mut from = temp(1, same);
    from[0] |= 1 << 2;
    words.extend(from);
    words.extend(from);
    words.push(62 | 1 << 24);
    let (needs, code) = translate(&words, "rgba8unorm").unwrap();
    assert_eq!((needs.temps, needs.group), (2, [8, 8, 1]));
    assert!(code.contains("r0 = bitcast<vec4<u32>>((bitcast<vec4<f32>>(r1.xyzw) + bitcast<vec4<f32>>(r1.xyzw)));"), "{code}");
    assert!(code.contains("return;"));
    words.push(200 | 1 << 24);
    assert_eq!(translate(&words, "rgba8unorm").unwrap_err(), 200);
    assert!(translate(&words[..12], "rgba8unorm").is_err());
}
