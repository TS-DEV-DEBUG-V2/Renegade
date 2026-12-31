// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/jobs.rs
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

//! Compute jobs with storage buffers, shared memory and images.

use super::*;

const JOB: u64 = 0x3_8000;
pub const BUFFER: u64 = 0x3_9000;
pub const EXIT: u64 = 0xe300_0000_0007_000f;

/// Launches a program in groups of 4 by 1 by 1, with `DATA` bytes of storage at `BUFFER`.
pub fn launch(m: &mut Machine, code: &[u64], groups: [u32; 3], after: &[(u32, Vec<u32>)]) {
    let mut channel = Channel::default();
    launch_on(&mut channel, m, code, groups, after, true);
    channel.complete(m);
}

pub fn launch_on(channel: &mut Channel, m: &mut Machine, code: &[u64], groups: [u32; 3], after: &[(u32, Vec<u32>)], semaphore: bool) {
    launch_at(channel, m, BUFFER, code, groups, after, semaphore);
}

/// The same with the storage somewhere else.
pub fn launch_at(
    channel: &mut Channel, m: &mut Machine, buffer: u64, code: &[u64], groups: [u32; 3], after: &[(u32, Vec<u32>)], semaphore: bool,
) {
    const DATA: u32 = 0x100;
    // Without a header.
    m.write(CODE, &shader(&[], code)[80..]);
    // The first storage buffer, where drivers put it.
    let place: Vec<u8> = [buffer as u32, 0, DATA].iter().flat_map(|v| v.to_le_bytes()).collect();
    m.write(CONSTANTS + 0x40, &place);
    let mut job = [0u32; 64];
    job[12] = groups[0];
    job[13] = groups[1] | groups[2] << 16;
    job[17] = 64;
    job[18] = 4 << 16;
    job[19] = 1 | 1 << 16;
    job[20] = 1;
    job[29] = CONSTANTS as u32;
    job[30] = 0x100 << 15;
    m.write(JOB, &job.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    let mut commands = Vec::new();
    let mut set = |subchannel: u32, method: u32, values: &[u32]| {
        commands.push(1 << 29 | (values.len() as u32) << 16 | subchannel << 13 | method);
        commands.extend_from_slice(values);
    };
    set(1, 0x582, &[0, CODE as u32]);
    set(1, 0x55d, &[0, TEXTURES as u32]);
    set(1, 0x557, &[0, SAMPLERS as u32]);
    set(1, 0x982, &[0]);
    set(1, 0xad, &[(JOB >> 8) as u32]);
    set(1, 0xaf, &[3]);
    // A semaphore, after which memory has to be right.
    if semaphore {
        set(0, 0x6c0, &[0, 0x3_a000, 1, 1 << 28]);
    }
    after.iter().for_each(|(method, values)| set(0, *method, values));
    let bytes: Vec<u8> = commands.iter().flat_map(|c| c.to_le_bytes()).collect();
    m.write(COMMANDS, &bytes);
    channel.run(m, Entry { at: COMMANDS, words: commands.len() });
}

pub fn machine() -> Option<Machine> {
    let Some((device, queue)) = pollster::block_on(renegaderender::open()) else {
        eprintln!("no GPU here, so this is not tested");
        return None;
    };
    Some(Machine { memory: vec![0; 0x5_0000], renderer: Box::new(AheadRenderer::new(device, queue).unwrap()) })
}

/// r = a constant of buffer 0, by its word.
fn constant(r: u64, word: u64) -> u64 {
    0x4c98_0780_0007_0000 | word << 20 | r
}

fn special(r: u64, which: u64) -> u64 {
    0xf0c8_0000_0007_0000 | which << 20 | r
}

/// r8 = the number of the invocation in the whole job, r2 = its address in the buffer, r3 the upper half of that.
pub fn start() -> Vec<u64> {
    vec![
        special(4, 0x21),
        special(5, 0x25),
        0x5c18 << 48 | 4 << 20 | 2 << 39 | 7 << 16 | 5 << 8 | 8,
        constant(6, 16),
        constant(3, 17),
        0x5c18 << 48 | 6 << 20 | 2 << 39 | 7 << 16 | 8 << 8 | 2,
    ]
}

#[test]
fn storage_buffers_and_shared_memory() {
    let Some(mut m) = machine() else { return };
    let words = |m: &Machine, from: u64, count: usize| -> Vec<u32> {
        let data = &m.memory[from as usize..][..count * 4];
        data.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
    };
    let before: Vec<u8> = (0..16u32).flat_map(|i| (i * 10).to_le_bytes()).collect();
    m.write(BUFFER, &before);
    // Each word plus its own number, 128 bytes further.
    let mut code = start();
    code.extend([
        0xeed4_2000_0007_0000 | 2 << 8 | 9,
        0x5c10 << 48 | 8 << 20 | 7 << 16 | 9 << 8 | 9,
        0xeedc_2000_0007_0000 | 0x80 << 20 | 2 << 8 | 9,
        EXIT,
    ]);
    launch(&mut m, &code, [2, 1, 1], &[]);
    assert_eq!(words(&m, BUFFER + 0x80, 9), [0, 11, 22, 33, 44, 55, 66, 77, 0], "sums");

    // Everybody adds its number to the first word, and leaves 1 in one byte.
    let mut code = start();
    code.extend([
        0xed00_0000_0007_0000 | 8 << 20 | 6 << 8 | 0xff,
        0x0100_0000_0017_f009,
        0x5c10 << 48 | 8 << 20 | 7 << 16 | 6 << 8 | 10,
        0xeed8_2000_0007_0000 | 0x40 << 20 | 10 << 8 | 9,
        EXIT,
    ]);
    m.write(BUFFER, &[0; 0x100]);
    launch(&mut m, &code[..code.len() - 2].iter().copied().chain([EXIT]).collect::<Vec<_>>(), [2, 1, 1], &[]);
    assert_eq!(words(&m, BUFFER, 1), [28], "a sum of all numbers");

    // Each one takes what its neighbor left in shared memory.
    let mut code = start();
    code.extend([
        0x5c48_0000_0007_0000 | 0xff << 20 | 4 << 8 | 7,
        0x3848_0000_0027_0000 | 4 << 8 | 7,
        0xef5c_0000_0007_0000 | 7 << 8 | 8,
        0xf0a8_1b80_0007_0000,
        0x3847_0000_0047_0000 | 7 << 8 | 7 & 0,
        EXIT,
    ]);
    let code: Vec<u64> = code[..start().len() + 1]
        .iter()
        .copied()
        .chain([
            0x3848_0000_0027_0000 | 4 << 8 | 7,
            0xef5c_0000_0007_0000 | 7 << 8 | 8,
            0xf0a8_1b80_0007_0000,
            // The place of the other one of a pair.
            0x3847_0400_0047_0000 | 7 << 8 | 7,
            0xef4c_0000_0007_0000 | 7 << 8 | 9,
            0xeedc_2000_0007_0000 | 2 << 8 | 9,
            EXIT,
        ])
        .collect();
    launch(&mut m, &code, [2, 1, 1], &[]);
    assert_eq!(words(&m, BUFFER, 8), [1, 0, 3, 2, 5, 4, 7, 6], "from the neighbor");
}

/// Without anything that looks at memory in the commands, results are there when the work is said to be done.
#[test]
fn results_are_there_at_the_end() {
    let Some(mut m) = machine() else { return };
    let mut channel = Channel::default();
    let mut code = start();
    code.extend([0xeedc_2000_0007_0000 | 2 << 8 | 8, EXIT]);
    m.write(BUFFER, &[9; 0x100]);
    launch_on(&mut channel, &mut m, &code, [1, 1, 1], &[], false);
    channel.finish(&mut m);
    let first: Vec<u8> = (0..4u32).flat_map(u32::to_le_bytes).chain([9; 4]).collect();
    assert_eq!(m.memory[BUFFER as usize..][..20], first);
}

/// A program writes to a texture, and a draw then sees it.
#[test]
fn images() {
    let Some(mut m) = machine() else { return };
    let f = f32::to_bits;
    let texture = shapes::description(1, 0x08, 2, [4, 4, 1]);
    m.write(TEXTURES, &texture);
    // The handle and a color.
    let numbers: Vec<u8> = [0, f(1.0), f(0.5), 0].iter().flat_map(|v| v.to_le_bytes()).collect();
    m.write(CONSTANTS, &numbers);
    let code = [
        special(4, 0x21),
        special(5, 0x25),
        constant(8, 1),
        constant(9, 2),
        constant(10, 3),
        constant(11, 1),
        // Its place is the number in the group and that of the group.
        0xeb28_0000_00f7_0000 | 3 << 33 | 4 << 8 | 8,
        EXIT,
    ];
    launch(&mut m, &code, [2, 1, 1], &[]);
    let sample = 0xc038u64 << 48 | 1 << 55 | 2 << 28 | 1 << 31 | 0xff << 20 | 7 << 16 | 4 << 8 | 8;
    let mut at = |x: f32, y: f32| run_fragment(&mut m, &[sample], [f(x), f(y), 0]);
    assert_eq!(at(0.6, 0.1), f(1.0) & 0xff_ffff, "a written pixel");
    assert_eq!(at(0.6, 0.9), 0, "another one");
}
