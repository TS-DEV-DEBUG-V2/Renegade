// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/draw.rs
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

//! Command lists in, pixels out: the 3D engine, translated shaders and the host's GPU together.

use renegaderender::{AheadRenderer, GpuRenderer};
use renegademaxwell::render::Renderer;
use renegademaxwell::{Channel, Entry, Host};

#[path = "parts/begun.rs"]
mod begun;
#[path = "parts/copies.rs"]
mod copies;
#[path = "parts/counts.rs"]
mod counts;
#[path = "parts/doubles.rs"]
mod doubles;
#[path = "parts/feedback.rs"]
mod feedback;
#[path = "parts/jobs.rs"]
mod jobs;
#[path = "parts/later.rs"]
mod later;
#[path = "parts/patches.rs"]
mod patches;
#[path = "parts/rare.rs"]
mod rare;
#[path = "parts/shapes.rs"]
mod shapes;
#[path = "parts/sprites.rs"]
mod sprites;
#[path = "parts/stages.rs"]
mod stages;
#[path = "parts/windows.rs"]
mod windows;

const TARGET: u64 = 0x1_0000;
const CODE: u64 = 0x2_0000;
const VERTICES: u64 = 0x3_0000;
const CONSTANTS: u64 = 0x3_1000;
const TEXTURES: u64 = 0x3_2000;
const SAMPLERS: u64 = 0x3_3000;
const TEXELS: u64 = 0x3_4000;
const COMMANDS: u64 = 0x4_0000;
const SIDE: u32 = 64;

struct Machine {
    memory: Vec<u8>,
    renderer: Box<dyn Renderer>,
}

impl Host for Machine {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        let Some(data) = self.memory.get(at as usize..at as usize + out.len()) else { return false };
        out.copy_from_slice(data);
        true
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        let Some(to) = self.memory.get_mut(at as usize..at as usize + data.len()) else { return false };
        to.copy_from_slice(data);
        true
    }

    fn increment_syncpoint(&mut self, _: u32) {}

    fn time(&self) -> u64 {
        0
    }

    fn renderer(&mut self) -> Option<&mut dyn Renderer> {
        Some(self.renderer.as_mut())
    }
}

/// A shader with its header, and scheduling words where the hardware has them.
fn shader(header: &[(usize, u32)], code: &[u64]) -> Vec<u8> {
    let mut words = [0u32; 20];
    header.iter().for_each(|&(i, v)| words[i] = v);
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    for three in code.chunks(3) {
        out.extend_from_slice(&[0; 8]);
        three.iter().for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
    }
    out
}

/// Loads or stores 4 components of an attribute from or to registers from `r`.
fn attribute(store: bool, r: u64, at: u64) -> u64 {
    0xefd9_ff80_0007_ff00 + ((store as u64) << 48) * 0x18 | at << 20 | r
}

#[test]
fn draws_with_constants_blending_and_textures() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    let mut m = Machine { memory: vec![0; 0x5_0000], renderer: Box::new(AheadRenderer::new(device, queue).unwrap()) };
    const EXIT: u64 = 0xe300_0000_0007_000f;
    const SYNC: u64 = 0xf0f8_0000_0007_000f;
    // An instruction with the way from one place in the program to another.
    let place = |i: u64| (i + i / 3 + 1) * 8;
    let jump = |w: u64, from: u64, to: u64| w | (place(to) - place(from) - 8) << 20;
    let vertex = shader(
        &[],
        &[attribute(false, 0, 0x80), attribute(true, 0, 0x70), attribute(true, 0, 0x80), EXIT],
    );
    // r4 = w; the position as texture coordinates; a sample times a constant color.
    let all_perspective = 0xaa;
    let interpolate = |r: u64, at: u64| 0xe043_ff80_0047_ff00 | at << 28 | r;
    let times_constant = |r: u64| 0x4c68_1000_0007_0000 | r << 20 | r << 8 | r;
    let fragment = shader(
        &[(6, all_perspective), (18, 0xf)],
        &[
            0xe003_ff87_cff7_ff00,
            0x5080_0000_0047_0004,
            interpolate(0, 0x80),
            interpolate(1, 0x84),
            // Into r0 to r3, with the handle in the first word of the constants for textures.
            0xd830_0000_2017_0000,
            times_constant(0),
            times_constant(1),
            times_constant(2),
            times_constant(3),
            // If the fifth constant is not zero, which it is, green becomes zero.
            jump(0xe290_0000_0007_0000, 9, 15),
            0x4b64_0380_0047_ff07,
            jump(0xe240_0000_0008_000f, 11, 13),
            SYNC,
            0x0100_0000_0007_f001,
            SYNC,
            EXIT,
        ],
    );
    m.write(CODE, &vertex);
    m.write(CODE + 0x800, &fragment);
    // A triangle over the lower left half, in bytes that count as -1 to 1.
    m.write(VERTICES, &[0x81, 0x81, 0x7f, 0x81, 0x81, 0x7f]);
    let mut commands = Vec::new();
    let mut set = |method: u32, values: &[u32]| {
        commands.push(1 << 29 | (values.len() as u32) << 16 | method);
        commands.extend_from_slice(values);
    };
    let f = f32::to_bits;
    set(0x200, &[0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]);
    set(0x487, &[1]);
    let half = SIDE as f32 / 2.0;
    set(0x280, &[f(half), f(-half), f(0.5), f(half), f(half), f(0.5)]);
    set(0x680, &[0x1111]);
    set(0x360, &[f(0.0), f(0.0), f(1.0), f(1.0)]);
    set(0x674, &[0x3c]);
    // Texture and sampler 0: 1 pixel of white with half alpha, whose blue is replaced by zero.
    let rgba = 0x08 | 0b010_010_010_010 << 7 | (2 | 3 << 3 | 5 << 9) << 19;
    set(0x8e0, &[0x100, 0, TEXTURES as u32, 0]);
    set(0x8e4, &[rgba]);
    set(0x8e4, &[TEXELS as u32]);
    set(0x8e4, &[3 << 21]);
    set(0x8e4, &[0]);
    set(0x8e4, &[1 << 23]);
    set(0x8e4, &[1 << 31]);
    set(0x55c + 1, &[0, TEXTURES as u32]);
    set(0x557, &[0, SAMPLERS as u32]);
    set(0x8e0, &[0x100, 0, TEXELS as u32, 0]);
    set(0x8e4, &[0x80ff_ffff]);
    // Constant buffer 0 has the color, and buffer 15 the texture handle.
    set(0x8e0, &[0x100, 0, CONSTANTS as u32, 0]);
    [1.0, 0.5, 1.0, 1.0].iter().for_each(|&v| set(0x8e4, &[f(v)]));
    set(0x924, &[1]);
    set(0x8e0, &[0x100, 0, CONSTANTS as u32 + 0x100, 0]);
    set(0x924, &[15 << 4 | 1]);
    set(0x982, &[15]);
    set(0x582, &[0, CODE as u32]);
    set(0x810, &[0x11, 0]);
    set(0x850, &[0x51, 0x800]);
    // Two signed bytes for each vertex.
    set(0x458, &[0x18 << 21 | 1 << 27]);
    set(0x700, &[1 << 12 | 2, 0, VERTICES as u32]);
    set(0x7c0, &[0, VERTICES as u32 + 5]);
    // Source alpha over what is there.
    set(0x4cf, &[0, 0x8006, 0x4302, 0x4303]);
    set(0x4d8, &[1]);
    set(0x586, &[4]);
    set(0x35d, &[0, 3]);
    set(0x585, &[0]);
    let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
    m.write(COMMANDS, &bytes);
    let mut channel = Channel::default();
    channel.run(&mut m, Entry { at: COMMANDS, words: commands.len() });
    channel.complete(&mut m);

    let mut pixels = Vec::new();
    assert_eq!(m.renderer.picture(TARGET, &mut pixels), Some((SIDE, SIDE)));
    let pixel = |x: u32, y: u32| &pixels[((y * SIDE + x) * 4) as usize..][..3];
    // Above the diagonal there is only the cleared blue.
    assert_eq!(pixel(60, 4), [0, 0, 255]);
    // Below it red 1, green a half and no blue cover half of it.
    let inside = pixel(4, 60);
    for (is, wanted) in inside.iter().zip([128i32, 64, 127]) {
        assert!((*is as i32 - wanted).abs() <= 1, "{inside:?}");
    }

    // Whoever writes the target from elsewhere replaces the picture.
    m.renderer.written(TARGET, 4);
    assert!(!m.renderer.has_target(TARGET));
}

/// Runs an instruction on r4, r5 and r6, and returns what it leaves in r8.
fn compute(m: &mut Machine, instruction: u64, operands: [u32; 3]) -> u32 {
    run_fragment(m, &[instruction], operands)
}

/// The same for several instructions.
fn run_fragment(m: &mut Machine, instructions: &[u64], operands: [u32; 3]) -> u32 {
    run_after(m, &[], instructions, operands)
}

/// The same after other commands.
fn run_after(m: &mut Machine, before: &[(u32, Vec<u32>)], instructions: &[u64], [x, y, z]: [u32; 3]) -> u32 {
    const EXIT: u64 = 0xe300_0000_0007_000f;
    let vertex = shader(&[], &[attribute(false, 0, 0x80), attribute(true, 0, 0x70), EXIT]);
    let load = |r: u64| 0x4c98_0780_0007_0000 | (r - 4) << 20 | r;
    let mut code = vec![load(4), load(5), load(6)];
    code.extend_from_slice(instructions);
    // Each byte of the result as a color.
    code.extend((0..4).map(|i| 0x5cb8_0000_0087_0200 | i << 41 | i));
    code.extend((0..4).map(|i| 0x4c68_1000_0037_0000 | i << 8 | i));
    code.push(EXIT);
    m.write(CODE, &vertex);
    m.write(CODE + 0x800, &shader(&[(18, 0xf)], &code));
    m.write(VERTICES, &[0x81, 0x81, 0x7f, 0x81, 0x81, 0x7f]);
    let constants: Vec<u8> = [x, y, z, (1f32 / 255.0).to_bits()].iter().flat_map(|v| v.to_le_bytes()).collect();
    m.write(CONSTANTS, &constants);
    let mut commands = Vec::new();
    let mut set = |method: u32, values: &[u32]| {
        commands.push(1 << 29 | (values.len() as u32) << 16 | method);
        commands.extend_from_slice(values);
    };
    let f = f32::to_bits;
    before.iter().for_each(|(method, values)| set(*method, values));
    set(0x55d, &[0, TEXTURES as u32]);
    set(0x557, &[0, SAMPLERS as u32]);
    set(0x8e0, &[0x100, 0, CONSTANTS as u32 + 0x100, 0]);
    set(0x924, &[15 << 4 | 1]);
    set(0x982, &[15]);
    set(0x200, &[0, TARGET as u32, 4, 4, 0xd5, 0, 1]);
    set(0x487, &[1]);
    set(0x280, &[f(2.0), f(-2.0), f(0.5), f(2.0), f(2.0), f(0.5)]);
    set(0x680, &[0x1111]);
    set(0x8e0, &[0x100, 0, CONSTANTS as u32, 0]);
    set(0x924, &[1]);
    set(0x582, &[0, CODE as u32]);
    set(0x810, &[0x11, 0]);
    set(0x850, &[0x51, 0x800]);
    set(0x458, &[0x18 << 21 | 1 << 27]);
    set(0x700, &[1 << 12 | 2, 0, VERTICES as u32]);
    set(0x7c0, &[0, VERTICES as u32 + 5]);
    set(0x586, &[4]);
    set(0x35d, &[0, 3]);
    let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
    m.write(COMMANDS, &bytes);
    let mut channel = Channel::default();
    channel.run(m, Entry { at: COMMANDS, words: commands.len() });
    channel.complete(m);
    let mut pixels = Vec::new();
    m.renderer.picture(TARGET, &mut pixels).expect("something was drawn");
    // Pictures have no alpha, so the highest byte is lost.
    u32::from_le_bytes(pixels[3 * 16..][..4].try_into().unwrap()) & 0xff_ffff
}

#[test]
fn whole_numbers() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    let mut m = Machine { memory: vec![0; 0x5_0000], renderer: Box::new(GpuRenderer::new(device, queue)) };
    // r8 = r4 op r5, with r6 where there is a third operand.
    const REGISTERS: u64 = 5 << 20 | 7 << 16 | 4 << 8 | 8;
    const THIRD: u64 = 6 << 39;
    let register = |top: u64| top << 48 | REGISTERS;
    let immediate = |top: u64, v: u64| top << 48 | v << 20 | 7 << 16 | 4 << 8 | 8;
    // From a register alone, as r8 = op r5, with the sizes of both sides.
    let convert = |top: u64, sizes: u64| top << 48 | 5 << 20 | 7 << 16 | sizes << 8 | 8;
    let f = f32::to_bits;
    let cases: &[(&str, u64, [u32; 3], u32)] = &[
        ("add", register(0x5c10), [5, 7, 0], 12),
        ("subtract", register(0x5c11), [5, 7, 0], -2i32 as u32),
        ("add immediate", immediate(0x3810, 0x123), [5, 0, 0], 0x128),
        ("add negative immediate", immediate(0x3910, 0x7ffff), [5, 0, 0], 4),
        ("add 32 bits", immediate(0x1c00, 0x12_3456), [1, 0, 0], 0x12_3457),
        ("shift and add", register(0x5c18) | 3 << 39, [5, 7, 0], 47),
        ("and", register(0x5c40), [0xff00, 0x0ff0, 0], 0x0f00),
        ("or", register(0x5c40) | 1 << 41, [0xff00, 0x0ff0, 0], 0xfff0),
        ("xor", register(0x5c40) | 2 << 41, [0xff00, 0x0ff0, 0], 0xf0f0),
        ("and not", register(0x5c40) | 1 << 40, [0xff00, 0x0ff0, 0], 0xf000),
        ("and 32 bits", immediate(0x0400, 0x12_3456), [0xffff, 0, 0], 0x3456),
        ("shift left", register(0x5c48), [0x81, 4, 0], 0x810),
        ("shift left by too much", register(0x5c48), [1, 32, 0], 0),
        ("shift left and wrap", register(0x5c48) | 1 << 39, [1, 33, 0], 2),
        ("shift right", register(0x5c28), [0x8000_0000, 12, 0], 0x8_0000),
        ("shift right with sign", register(0x5c29), [0x8000_0000, 12, 0], 0xfff8_0000),
        ("shift right by too much", register(0x5c28), [0x8000_0000, 40, 0], 0),
        ("smaller", register(0x5c21) | 7 << 39, [-3i32 as u32, 2, 0], -3i32 as u32),
        ("smaller without sign", register(0x5c20) | 7 << 39, [-3i32 as u32, 2, 0], 2),
        ("larger", register(0x5c21) | 15 << 39, [-3i32 as u32, 2, 0], 2),
        ("part", register(0x5c00), [0x1234_5678, 0x0c04, 0], 0x567),
        ("part with sign", register(0x5c01), [0x0000_0f80, 0x0804, 0], 0xffff_fff8),
        ("product", register(0x5b00) | THIRD, [0x1_0003, 0x2_0005, 100], 115),
        ("product of high halves", register(0x5b20) | THIRD | 1 << 35, [7 << 16, 9 << 16, 1], 64),
        ("shifted product", register(0x5b00) | THIRD | 1 << 36, [3, 5, 1], 15 << 16 | 1),
        ("product with sign", register(0x5b03) | THIRD, [0xffff, 5, 0], -5i32 as u32),
        ("merged product", register(0x5b00) | THIRD | 1 << 37, [3, 0x25, 1], 0x25 << 16 | 0x70),
        ("float to integer", convert(0x5cb0, 0x1a) | 3 << 39, [0, f(-2.9), 0], -2i32 as u32),
        ("float to integer down", convert(0x5cb0, 0x1a) | 1 << 39, [0, f(-2.1), 0], -3i32 as u32),
        ("large float to integer", convert(0x5cb0, 0x1a) | 3 << 39, [0, f(1e20), 0], 0x7fff_ffff),
        ("negative float to unsigned", convert(0x5cb0, 0x0a) | 3 << 39, [0, f(-5.0), 0], 0),
        ("float to 16 bits", convert(0x5cb0, 0x09) | 3 << 39, [0, f(1234.6), 0], 1234),
        ("large float to 16 bits", convert(0x5cb0, 0x09) | 3 << 39, [0, f(70000.0), 0], 0xffff),
        ("float to a byte with sign", convert(0x5cb0, 0x18) | 3 << 39, [0, f(-300.0), 0], -128i32 as u32),
        ("float product and sum 32 bits", 0x0c00 << 48 | (f(2.5) as u64) << 20 | 7 << 16 | 4 << 8 | 8, [f(1.5), 0, 0], f(3.75)),
        ("integer to float", convert(0x5cb8, 0x2a), [0, -3i32 as u32, 0], f(-3.0)),
        ("unsigned to float", convert(0x5cb8, 0x0a), [0, 0x1234, 0], f(4660.0)),
        ("add float 32 bits", immediate(0x0800, f(2.25) as u64), [f(0.5), 0, 0], f(2.75)),
        ("float product 32 bits", immediate(0x1e00, f(2.5) as u64), [f(1.3), 0, 0], f(3.25)),
        ("scaled float product", register(0x5c68) | 6 << 41, [f(1.3), f(2.5), 0], f(1.3 * 2.5 * 2.0)),
        ("sum of three", register(0x5cc0) | THIRD, [5, 7, 9], 21),
        ("sum of three with halves", register(0x5cc0) | THIRD | 1 << 35 | 2 << 33, [0x1_0005, 0x7_0001, 9], 21),
        ("shifted sum", register(0x5bd0) | 4 << 39, [3, 5, 0], 53),
        ("shifted sum of the high part", register(0x5bd8) | THIRD | 4 << 28, [0xf000_0000, 5, 1], 0x1f + 5),
        ("highest bit", convert(0x5c30, 0), [0, 0x1234, 0], 12),
        ("no highest bit", convert(0x5c30, 0), [0, 0, 0], 0xffff_ffff),
        ("shift to the top", convert(0x5c30, 0) | 1 << 41, [0, 0x1234, 0], 19),
        ("count of bits", convert(0x5c08, 0), [0, 0xf0f1, 0], 9),
        ("bits put in", register(0x5bf0) | THIRD, [0xab, 0x0808, 0x12_3456], 0x12_ab56),
        ("long shift right", register(0x5cf8) | THIRD, [0x8000_0000, 4, 0x3], 0x3800_0000),
        ("long shift left", register(0x5bf8) | THIRD, [0x8000_0000, 4, 0x3], 0x38),
        ("choice by bits", register(0x5be0) | THIRD | 0xca << 28, [0xff00, 0x1234, 0x5678], 0x1278),
        ("whole product", register(0x5c38), [1234, 567, 0], 1234 * 567),
        ("high half of a product", register(0x5c38) | 1 << 39, [0x8000_0001, 0x10, 0], 8),
        ("high half with signs", register(0x5c38) | 7 << 39, [-2i32 as u32, 3, 0], -1i32 as u32),
        ("product and sum", register(0x5a00) | THIRD, [12, 34, 5], 413),
        ("byte with sign", convert(0x5ce0, 0x32 & !0x3c) | 1 << 13 | 1 << 41, [0, 0x8000, 0], 0xffff_ff80),
        ("kept in range", convert(0x5ce0, 0) | 2 << 10 | 1 << 50, [0, 0x1234, 0], 0xff),
        ("half to float", convert(0x5ca8, 0x06), [0, 0x4100, 0], f(2.5)),
        ("float to half", convert(0x5ca8, 0x09), [0, f(2.5), 0], 0x4100),
        ("computed constant", 0xef94_0000_0007_0408, [8, 0, 0xab_cdef], 0xab_cdef),
    ];
    for &(name, instruction, operands, wanted) in cases {
        let got = compute(&mut m, instruction, operands);
        assert_eq!(got, wanted & 0xff_ffff, "{name}: {got:#x} instead of {wanted:#x}");
    }
}

/// How fast a value changes from one pixel to the next, found the way that compilers write it.
#[test]
fn differences_between_neighbors() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    let mut m = Machine { memory: vec![0; 0x5_0000], renderer: Box::new(GpuRenderer::new(device, queue)) };
    let mut run = |body: &[u64]| {
        // r9 = 3 * x + 5 * y of the pixel, for `finish`, which turns r8 into bytes.
        let mut code = vec![
            0xe003_ff87_0ff7_ff09 & !(0xffff << 28) | 0x70 << 28,
            0xe003_ff87_0ff7_ff0a & !(0xffff << 28) | 0x74 << 28,
            0x5c68_1000_0000_0000 | 5 << 20 | 7 << 16 | 9 << 8 | 9,
            0x5c68_1000_0000_0000 | 6 << 20 | 7 << 16 | 10 << 8 | 10,
            0x5c58_1000_0000_0000 | 10 << 20 | 7 << 16 | 9 << 8 | 9,
        ];
        code.extend_from_slice(body);
        code.push(0x5cb0_0180_0000_0000 | 8 << 20 | 7 << 16 | 0x1a << 8 | 8);
        run_fragment(&mut m, &code, [0, 3f32.to_bits(), 5f32.to_bits()])
    };
    let neighbor = |side: u64| 0xef17_700c_f007_0000 | side << 20 | 9 << 8 | 8;
    let sum = |signs: u64| 0x50f8_0000_0007_0000 | signs << 28 | 9 << 20 | 8 << 8 | 8;
    assert_eq!(run(&[neighbor(1), sum(0x99)]), 3);
    assert_eq!(run(&[neighbor(2), sum(0xa5)]), 5);
}

/// Two instances add up in the lower left half, and mark it in the stencil. Then a rectangle over everything adds the
/// second level of a texture where the mark is. All of it goes to two targets.
#[test]
fn targets_stencil_instances_and_levels() {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return;
    };
    let mut m = Machine { memory: vec![0; 0x5_0000], renderer: Box::new(AheadRenderer::new(device, queue).unwrap()) };
    const EXIT: u64 = 0xe300_0000_0007_000f;
    const SECOND: u64 = TARGET + 0x4000;
    const DEPTH: u64 = TARGET + 0x8000;
    const COLORS: u64 = VERTICES + 0x100;
    let vertex = shader(
        &[],
        &[
            attribute(false, 0, 0x80),
            attribute(false, 4, 0x90),
            attribute(true, 0, 0x70),
            attribute(true, 4, 0x90),
            EXIT,
        ],
    );
    let interpolate = |r: u64, at: u64| 0xe043_ff80_0047_ff00 | at << 28 | r;
    let copy = |to: u64, from: u64| 0x5c98_0780_0007_0000 | from << 20 | to;
    let number = |r: u64, v: f32| 0x0100_0000_0007_f000 | (v.to_bits() as u64) << 20 | r;
    let mut colored = vec![0xe003_ff87_cff7_ff00, 0x5080_0000_0047_0004];
    colored.extend((0..4).map(|i| interpolate(i, 0x90 + i * 4)));
    let sample = 0xc038 << 48 | 3 << 55 | 0xf << 31 | 2 << 28 | 10 << 20 | 7 << 16 | 8 << 8;
    let mut textured = vec![number(8, 0.5), number(9, 0.5), number(10, 1.0), sample];
    for code in [&mut colored, &mut textured] {
        code.extend((0..4).map(|i| copy(i + 4, i)));
        code.push(EXIT);
    }
    m.write(CODE, &vertex);
    m.write(CODE + 0x800, &shader(&[(6, 0xaa00), (18, 0xff)], &colored));
    m.write(CODE + 0x1000, &shader(&[(18, 0xff)], &textured));
    let (low, high) = (0x81, 0x7f);
    m.write(VERTICES, &[low, low, high, low, low, high, low, low, high, low, low, high, high, high]);
    let colors = [1f32, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
    m.write(COLORS, &colors.iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<_>>());
    // 2 by 2 pixels of red, and one of blue.
    m.write(TEXELS, &[255, 0, 0, 255].repeat(128));
    m.write(TEXELS + 512, &[0, 0, 255, 255].repeat(128));
    let rgba = 0x08 | 0b010_010_010_010 << 7 | (2 | 3 << 3 | 4 << 6 | 5 << 9) << 19;
    let texture = [rgba, TEXELS as u32, 3 << 21, 1 << 28, 1 | 1 << 23, 1 | 1 << 31, 0, 1 << 4];
    m.write(TEXTURES, &texture.iter().flat_map(|w: &u32| w.to_le_bytes()).collect::<Vec<_>>());
    m.write(SAMPLERS + 4, &(1u32 | 1 << 4 | 2 << 6).to_le_bytes());
    m.write(SAMPLERS + 8, &(0xf00u32 << 12).to_le_bytes());

    let mut commands = Vec::new();
    let mut set = |method: u32, values: &[u32]| {
        commands.push(1 << 29 | (values.len() as u32) << 16 | method);
        commands.extend_from_slice(values);
    };
    let f = f32::to_bits;
    let half = SIDE as f32 / 2.0;
    set(0x200, &[0, TARGET as u32, SIDE, SIDE, 0xd5, 0, 1]);
    set(0x210, &[0, SECOND as u32, SIDE, SIDE, 0xcf, 0, 1]);
    set(0x487, &[2 | 1 << 7]);
    set(0x3f8, &[0, DEPTH as u32, 0x14]);
    set(0x48a, &[SIDE, SIDE]);
    set(0x54e, &[1]);
    set(0x280, &[f(half), f(-half), f(0.5), f(half), f(half), f(0.5)]);
    set(0x680, &[0x1111, 0x1111]);
    set(0x364, &[f(1.0)]);
    set(0x368, &[0]);
    set(0x674, &[0x3f]);
    set(0x674, &[0x3c | 1 << 6]);
    set(0x55d, &[0, TEXTURES as u32]);
    set(0x557, &[0, SAMPLERS as u32]);
    set(0x8e0, &[0x100, 0, CONSTANTS as u32, 0]);
    set(0x924, &[15 << 4 | 1]);
    set(0x982, &[15]);
    set(0x582, &[0, CODE as u32]);
    set(0x810, &[0x11, 0]);
    set(0x850, &[0x51, 0x800]);
    set(0x458, &[0x18 << 21 | 1 << 27, 1 | 0x01 << 21 | 7 << 27]);
    set(0x700, &[1 << 12 | 2, 0, VERTICES as u32]);
    set(0x7c0, &[0, VERTICES as u32 + 13]);
    set(0x704, &[1 << 12 | 16, 0, COLORS as u32, 1]);
    set(0x7c2, &[0, COLORS as u32 + 31]);
    set(0x621, &[1]);
    // The sum of colors.
    set(0x4cf, &[0, 0x8006, 0x4001, 0x4001]);
    set(0x4d8, &[1, 1]);
    // The stencil becomes 1.
    set(0x4e0, &[1, 0x1e00, 0x1e00, 0x1e01, 0x207, 1, 0xff, 0xff]);
    for instance in [0, 1 << 26] {
        set(0x586, &[4 | instance]);
        set(0x35d, &[0, 3]);
        set(0x585, &[0]);
    }
    set(0x4e1, &[0x1e00, 0x1e00, 0x1e00, 0x202]);
    set(0x851, &[0x1000]);
    set(0x586, &[5]);
    set(0x35d, &[3, 4]);
    let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
    m.write(COMMANDS, &bytes);
    let mut channel = Channel::default();
    channel.run(&mut m, Entry { at: COMMANDS, words: commands.len() });
    channel.complete(&mut m);

    for target in [TARGET, SECOND] {
        let mut pixels = Vec::new();
        assert_eq!(m.renderer.picture(target, &mut pixels), Some((SIDE, SIDE)));
        let pixel = |x: u32, y: u32| &pixels[((y * SIDE + x) * 4) as usize..][..3];
        assert_eq!((pixel(4, 60), pixel(60, 4)), (&[255; 3][..], &[0; 3][..]), "target {target:#x}");
    }
}
