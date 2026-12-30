// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/images.rs
//   Part of: renegademaxwell - the guest's GPU: command engines, textures and shader translation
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

//! Textures that programs write to, or read without a sampler.

use super::*;
use crate::render::Format;

/// An image as a program uses it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Image {
    pub handle: Handle,
    pub shape: Shape,
    pub loads: bool,
    pub stores: bool,
    /// Whether it changes pixels in one step.
    pub atomics: bool,
}

/// What the host calls a format, if images can have it.
fn name(format: Format) -> Option<&'static str> {
    use Format::*;
    Some(match format {
        Rgba8 | Rgba8Srgb => "rgba8unorm",
        Rgba8Snorm => "rgba8snorm",
        Rgba8Uint => "rgba8uint",
        Rgba8Sint => "rgba8sint",
        Bgra8 | Bgra8Srgb => "bgra8unorm",
        Rgb10A2 => "rgb10a2unorm",
        Rgb10A2Uint => "rgb10a2uint",
        Rg11B10Float => "rg11b10ufloat",
        R8 => "r8unorm",
        R8Snorm => "r8snorm",
        R8Uint => "r8uint",
        R8Sint => "r8sint",
        Rg8 => "rg8unorm",
        Rg8Snorm => "rg8snorm",
        Rg8Uint => "rg8uint",
        Rg8Sint => "rg8sint",
        R16 => "r16unorm",
        R16Snorm => "r16snorm",
        R16Uint => "r16uint",
        R16Sint => "r16sint",
        R16Float => "r16float",
        Rg16 => "rg16unorm",
        Rg16Snorm => "rg16snorm",
        Rg16Uint => "rg16uint",
        Rg16Sint => "rg16sint",
        Rg16Float => "rg16float",
        Rgba16 => "rgba16unorm",
        Rgba16Snorm => "rgba16snorm",
        Rgba16Uint => "rgba16uint",
        Rgba16Sint => "rgba16sint",
        Rgba16Float => "rgba16float",
        R32Uint => "r32uint",
        R32Sint => "r32sint",
        R32Float => "r32float",
        Rg32Uint => "rg32uint",
        Rg32Sint => "rg32sint",
        Rg32Float => "rg32float",
        Rgba32Uint => "rgba32uint",
        Rgba32Sint => "rgba32sint",
        Rgba32Float => "rgba32float",
        _ => return None,
    })
}

/// Whether programs can use a texture of this format as an image.
pub fn is_image(format: Format) -> bool {
    name(format).is_some()
}

/// The variable of an image and its functions.
pub(super) fn declare(p: char, index: usize, image: &Image, format: Format, binding: usize) -> (String, String) {
    let dimension = match image.shape {
        Shape::Volume => "3d",
        shape if shape.has_layers() => "2d_array",
        _ => "2d",
    };
    // Only these can really be changed in one step. The others are read and written, which is nearly always the same.
    let is_atomic = image.atomics && matches!(format, Format::R32Uint | Format::R32Sint);
    let access = match (image.loads, image.stores) {
        _ if is_atomic => "atomic",
        (true, true) => "read_write",
        (true, false) => "read",
        _ => "write",
    };
    let host = name(format).unwrap_or("rgba8unorm");
    let variable =
        format!("@group(0) @binding({binding}) var {p}i{index}: texture_storage_{dimension}<{host}, {access}>;\n");
    let place = match image.shape {
        Shape::Volume => "at",
        shape if shape.has_layers() => "at.xy, at.z",
        _ => "at.xy",
    };
    let kind = format.kind();
    let mut w = String::new();
    if image.loads {
        writeln!(w, "fn {p}image{index}_load(at: vec3i) -> vec4u {{").unwrap();
        writeln!(w, "return bitcast<vec4u>(textureLoad({p}i{index}, {place}));\n}}").unwrap();
        // Whole pixels as they are in memory.
        let raw = match format {
            Format::Rgba8 | Format::Rgba8Srgb => "vec4u(pack4x8unorm(t), 0u, 0u, 0u)",
            Format::Rgba8Snorm => "vec4u(pack4x8snorm(t), 0u, 0u, 0u)",
            Format::Rg16 => "vec4u(pack2x16unorm(t.xy), 0u, 0u, 0u)",
            Format::Rg16Snorm => "vec4u(pack2x16snorm(t.xy), 0u, 0u, 0u)",
            Format::Rg16Float => "vec4u(pack2x16float(t.xy), 0u, 0u, 0u)",
            Format::Rgba16Float => "vec4u(pack2x16float(t.xy), pack2x16float(t.zw), 0u, 0u)",
            Format::Rgba8Uint => "vec4u(t.x | t.y << 8u | t.z << 16u | t.w << 24u, 0u, 0u, 0u)",
            Format::Rg16Uint => "vec4u(t.x | t.y << 16u, 0u, 0u, 0u)",
            Format::Rgba16Uint => "vec4u(t.x | t.y << 16u, t.z | t.w << 16u, 0u, 0u)",
            _ => "bitcast<vec4u>(t)",
        };
        writeln!(w, "fn {p}image{index}_bits(at: vec3i) -> vec4u {{ let t = textureLoad({p}i{index}, {place}); return {raw}; }}").unwrap();
    }
    if image.stores {
        let of = match kind {
            Kind::Uint => "v",
            Kind::Sint => "bitcast<vec4i>(v)",
            _ => "bitcast<vec4f>(v)",
        };
        // Whole pixels as they are in memory.
        let raw = match (format.bytes(), kind) {
            _ if matches!(format, Format::Rgba8 | Format::Rgba8Srgb) => "unpack4x8unorm(v.x)",
            _ if format == Format::Rgba8Snorm => "unpack4x8snorm(v.x)",
            _ if format == Format::Rg16Float => "vec4f(unpack2x16float(v.x), 0.0, 1.0)",
            _ if format == Format::Rgba16Float => "vec4f(unpack2x16float(v.x), unpack2x16float(v.y))",
            _ if format == Format::Rgba8Uint => "(vec4u(v.x) >> vec4u(0u, 8u, 16u, 24u) & vec4u(255u))",
            _ => of,
        };
        for (what, value) in [("store", of), ("raw", raw)] {
            writeln!(w, "fn {p}image{index}_{what}(at: vec3i, v: vec4u) {{").unwrap();
            writeln!(w, "textureStore({p}i{index}, {place}, {value});\n}}").unwrap();
        }
    }
    if image.atomics {
        w += &atomics(&format!("{p}image{index}"), &format!("{p}i{index}"), place, kind, is_atomic);
    }
    (variable, w)
}

/// The functions that change a pixel and return what was there before.
fn atomics(name: &str, variable: &str, place: &str, kind: Kind, is_atomic: bool) -> String {
    let (own, vector) = match kind {
        Kind::Uint => ("u32", "vec4u"),
        Kind::Sint => ("i32", "vec4i"),
        _ => ("f32", "vec4f"),
    };
    // What the host can do itself, and what has to be stored.
    let all = [
        ("add", "Add", "old + v"),
        ("fadd", "", "bitcast<u32>(bitcast<f32>(old) + bitcast<f32>(v))"),
        ("min", if kind == Kind::Uint { "Min" } else { "" }, "min(old, v)"),
        ("max", if kind == Kind::Uint { "Max" } else { "" }, "max(old, v)"),
        ("smin", if kind == Kind::Sint { "Min" } else { "" }, "bitcast<u32>(min(bitcast<i32>(old), bitcast<i32>(v)))"),
        ("smax", if kind == Kind::Sint { "Max" } else { "" }, "bitcast<u32>(max(bitcast<i32>(old), bitcast<i32>(v)))"),
        ("and", "And", "old & v"),
        ("or", "Or", "old | v"),
        ("xor", "Xor", "old ^ v"),
        ("exchange", "", "v"),
        ("increment", "", "select(old + 1u, 0u, old >= v)"),
        ("decrement", "", "select(old - 1u, v, old == 0u || old > v)"),
        ("compare", "", "select(old, v, old == c)"),
    ];
    let mut w = String::new();
    for (operation, host, new) in all {
        writeln!(w, "fn {name}_{operation}(at: vec3i, v: u32, c: u32) -> u32 {{").unwrap();
        writeln!(w, "let old = bitcast<u32>(textureLoad({variable}, {place}).x);").unwrap();
        if is_atomic && !host.is_empty() {
            writeln!(w, "textureAtomic{host}({variable}, {place}, bitcast<{own}>(v));").unwrap();
        } else {
            writeln!(w, "textureStore({variable}, {place}, {vector}(bitcast<{own}>({new})));").unwrap();
        }
        writeln!(w, "return old;\n}}").unwrap();
    }
    w
}

impl Translator<'_> {
    pub(super) fn image_operation(&mut self, w: u64, top: u32) -> Option<()> {
        let (data, a) = (bits(w, 0, 8), bits(w, 8, 8));
        // Those that only change a pixel do not want to know what was there.
        let only_changes = top & 0xffc0 == 0xeb40;
        let is_atomic = top < 0xeb00 || only_changes;
        let is_store = !is_atomic && top & 0x20 != 0;
        let is_raw = !is_atomic && bit(w, 52);
        let (shape, count) = match bits(w, 33, 3) {
            0 | 1 => (Shape::Flat, 1),
            2 => (Shape::Layers, 1),
            3 => (Shape::Flat, 2),
            4 => (Shape::Layers, 2),
            5 => (Shape::Volume, 3),
            _ => return None,
        };
        // One form of the atomic ones has the kind of number where others say that there is a register.
        let is_plain = top < 0xeb00 && !bit(w, 54);
        let has_register = !is_plain && !bit(w, 51);
        let register = has_register.then_some(bits(w, 39, 8));
        let handle = self.handle(w, register)?;
        // The layer comes after the place.
        let mut places: Vec<String> = (0..count).map(|i| format!("bitcast<i32>({})", self.reg(a + i))).collect();
        places.resize(2.max(count as usize), "0".into());
        if shape.has_layers() {
            places.push(format!("i32({} & 0xffffu)", self.reg(a + count)));
        }
        places.resize(3, "0".into());
        let known = self.out.images.iter().position(|i| i.handle == handle && i.shape == shape);
        let index = known.unwrap_or_else(|| {
            self.out.images.push(Image { handle, shape, loads: false, stores: false, atomics: false });
            self.out.images.len() - 1
        });
        let image = &mut self.out.images[index];
        image.stores |= is_store || is_atomic;
        image.loads |= !is_store;
        image.atomics |= is_atomic;
        let name = format!("{}mage{index}", self.prefix('i'));
        let places = places.join(", ");
        if is_atomic {
            if only_changes {
                let operation = memory::atomic(bits(w, 24, 3), bits(w, 20, 3))?;
                let v = self.reg(data);
                self.emit(format_args!("{name}_{operation}(vec3i({places}), {v}, 0u);"));
                return Some(());
            }
            // The other one has no room for it without a register, and then it is a whole number.
            let kind = match (is_plain, has_register) {
                (true, _) => bits(w, 51, 3),
                (_, true) => bits(w, 36, 3),
                _ => 0,
            };
            let b = bits(w, 20, 8);
            let swaps = top & 0xff80 == 0xea80;
            let operation = if swaps { "compare" } else { memory::atomic(bits(w, 29, 4), kind)? };
            let v = self.reg(if swaps { b + 1 } else { b });
            let c = if swaps { self.reg(b) } else { "0u".into() };
            self.emit(format_args!("{{ let old = {name}_{operation}(vec3i({places}), {v}, {c});"));
            self.set(data, "old");
            self.emit(format_args!("}}"));
        } else if is_store {
            let words = match (is_raw, bits(w, 20, 3)) {
                (false, _) => 4,
                (true, 4) => 1,
                (true, 5) => 2,
                (true, 6) => 4,
                _ => return None,
            };
            let part = |t: &mut Self, i: u32| if i < words && data as u8 != ZERO { t.reg(data + i) } else { "0u".into() };
            let values: Vec<String> = (0..4).map(|i| part(self, i)).collect();
            let what = if is_raw { "raw" } else { "store" };
            self.emit(format_args!("{name}_{what}(vec3i({places}), vec4u({}));", values.join(", ")));
        } else {
            if is_raw {
                let size = bits(w, 20, 3);
                self.emit(format_args!("{{ let t = {name}_bits(vec3i({places}));"));
                for i in 0..[1, 1, 1, 1, 1, 2, 4, 4][size as usize] {
                    // Small ones only have some bits of a word.
                    let value = match size {
                        0 => "(t.x & 0xffu)".into(),
                        1 => "bitcast<u32>(extractBits(bitcast<i32>(t.x), 0u, 8u))".into(),
                        2 => "(t.x & 0xffffu)".into(),
                        3 => "bitcast<u32>(extractBits(bitcast<i32>(t.x), 0u, 16u))".into(),
                        _ => format!("t[{i}]"),
                    };
                    self.set(data + i, &value);
                }
                self.emit(format_args!("}}"));
                return Some(());
            }
            self.emit(format_args!("{{ let t = {name}_load(vec3i({places}));"));
            for (i, c) in (0..4).filter(|c| bit(w, 20 + c)).enumerate() {
                self.set(data + i as u32, &format!("t[{c}]"));
            }
            self.emit(format_args!("}}"));
        }
        Some(())
    }
}
