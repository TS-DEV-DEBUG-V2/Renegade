// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/tests/commands.rs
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

use renegademaxwell::{Channel, Entry, Host};

const COMMANDS: u64 = 0x8_0000;

struct Machine {
    memory: Vec<u8>,
    syncpoints: Vec<u32>,
}

impl Host for Machine {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        let at = at as usize;
        self.memory.get(at..at + out.len()).map(|m| out.copy_from_slice(m)).is_some()
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        let at = at as usize;
        self.memory.get_mut(at..at + data.len()).map(|m| m.copy_from_slice(data)).is_some()
    }

    fn increment_syncpoint(&mut self, id: u32) {
        self.syncpoints.push(id);
    }

    fn time(&self) -> u64 {
        0x1122_3344_5566
    }
}

fn increasing(subchannel: u32, method: u32, data: &[u32]) -> Vec<u32> {
    let mut words = vec![1 << 29 | (data.len() as u32) << 16 | subchannel << 13 | method / 4];
    words.extend_from_slice(data);
    words
}

fn run(memory: Vec<u8>, lists: &[Vec<u32>]) -> Machine {
    let mut machine = Machine { memory, syncpoints: Vec::new() };
    let words = lists.concat();
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert!(machine.write(COMMANDS, &bytes));
    let entry = Entry::from(COMMANDS | (words.len() as u64) << 42);
    assert_eq!((entry.at, entry.words), (COMMANDS, words.len()));
    Channel::default().run(&mut machine, entry);
    machine
}

fn memory() -> Vec<u8> {
    let mut seed = 1u32;
    let mut memory = vec![0; 0x9_0000];
    for byte in &mut memory[..0x1_0000] {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        *byte = (seed >> 16) as u8;
    }
    memory
}

#[test]
fn copy_to_block_linear_and_back() {
    const COPY: u32 = 4;
    const LINE: u32 = 200;
    const LINES: u32 = 50;
    let tiled = [1 << 4 | 1 << 12, 320, 64, 1, 0, 5 << 16 | 40];
    let common = [0x2 | 1 << 2 | 1 << 9];
    let machine = run(
        memory(),
        &[
            increasing(COPY, 0x70c, &tiled),
            increasing(COPY, 0x400, &[0, 0, 0, 0x2_0000, LINE, 0, LINE, LINES]),
            increasing(COPY, 0x300, &[common[0] | 1 << 7]),
            increasing(COPY, 0x728, &tiled),
            increasing(COPY, 0x400, &[0, 0x2_0000, 0, 0x4_0000, 0, 256, LINE, LINES]),
            increasing(COPY, 0x300, &[common[0] | 1 << 8]),
        ],
    );
    let m = &machine.memory;
    for y in 0..LINES as usize {
        let (from, to) = (y * LINE as usize, 0x4_0000 + y * 256);
        assert_eq!(m[from..from + LINE as usize], m[to..to + LINE as usize], "line {y}");
        assert!(m[to + LINE as usize..to + 256].iter().all(|&b| b == 0), "after line {y}");
    }
    // The first bytes, at x 40 and y 5, are at 0x100 + 0x90 + 8 of the first GOB.
    assert_eq!(m[0x2_0198..0x2_01a0], m[..8]);
}

#[test]
fn remapped_fill_and_swap() {
    const COPY: u32 = 4;
    let swap = 2 | 1 << 4 | 4 << 12 | 3 << 20 | 3 << 24;
    let fill = 4 | 5 << 4 | 6 << 8 | 4 << 12 | 3 << 24;
    let machine = run(
        memory(),
        &[
            increasing(COPY, 0x700, &[0xaa, 0xbb, swap]),
            increasing(COPY, 0x400, &[0, 0, 0, 0x2_0000, 0, 0, 2, 1]),
            increasing(COPY, 0x300, &[2 | 3 << 7 | 1 << 10]),
            increasing(COPY, 0x708, &[fill]),
            increasing(COPY, 0x400, &[0xff, 0, 0, 0x100]),
            increasing(COPY, 0x300, &[2 | 3 << 7 | 1 << 10]),
        ],
    );
    let (m, original) = (&machine.memory, memory());
    assert_eq!(m[0x2_0000..0x2_0008], [m[2], m[1], m[0], 0xaa, m[6], m[5], m[4], 0xaa]);
    assert_eq!(m[0x100..0x108], [0xaa, 0xbb, original[0x102], 0xaa, 0xaa, 0xbb, original[0x106], 0xaa]);
}

#[test]
fn uploads_semaphores_and_syncpoints() {
    let mut data = vec![3 << 29 | 2 << 16 | 0x1b4 / 4];
    data.extend([0x0403_0201, 0x0605]);
    let machine = run(
        vec![0; 0x9_0000],
        &[
            increasing(0, 0x180, &[6, 1, 0, 0x100]),
            vec![4 << 29 | 1 << 16 | 0x1b0 / 4],
            data,
            increasing(0, 0x1b00, &[0, 0x200, 7, 1 << 28]),
            increasing(0, 0x1b00, &[0, 0x210, 8, 0]),
            increasing(0, 0x10, &[0, 0x220, 9, 2 | 1 << 24]),
            increasing(0, 0x2c8, &[1 << 20 | 5]),
            increasing(0, 0x70, &[0, 6 << 8 | 1]),
            // Waiting changes nothing.
            increasing(0, 0x70, &[0, 7 << 8]),
        ],
    );
    let m = &machine.memory;
    assert_eq!(m[0x100..0x108], [1, 2, 3, 4, 5, 6, 0, 0]);
    assert_eq!(m[0x200..0x208], [7, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(m[0x210..0x220], [8, 0, 0, 0, 0, 0, 0, 0, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0, 0]);
    assert_eq!(m[0x220..0x228], [9, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(machine.syncpoints, [5, 6]);
}

#[test]
fn constants_together_are_the_same_as_word_by_word() {
    let once = |method: u32, data: &[u32]| [&[5 << 29 | (data.len() as u32) << 16 | method / 4][..], data].concat();
    let same = |method: u32, data: &[u32]| [&[3 << 29 | (data.len() as u32) << 16 | method / 4][..], data].concat();
    let numbers: Vec<u32> = (1..40).collect();
    let mut all = increasing(0, 0, &[0xb197]);
    all.extend(increasing(0, 0x2380, &[0x1000, 0, 0x2000, 0x40]));
    all.extend(increasing(0, 0x2390, &numbers[..16]));
    all.extend(same(0x2394, &numbers[3..30]));
    all.extend(once(0x238c, &[0x204, 7, 8, 9]));
    all.extend(increasing(0, 0x238c, &[0x300, 1, 2]));
    let together = run(memory(), &[all.clone()]).memory;
    let apart: Vec<_> = all.iter().map(|&word| vec![word]).collect();
    assert!(together == run(memory(), &apart).memory);
    let word = |at: usize| u32::from_le_bytes(together[0x2000 + at..0x2004 + at].try_into().unwrap());
    assert_eq!([word(0x40), word(0x7c), word(0x80), word(0x204), word(0x20c), word(0x304)], [1, 16, 4, 7, 9, 2]);
}
