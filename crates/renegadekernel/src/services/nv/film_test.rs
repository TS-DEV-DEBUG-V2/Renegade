// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/nv/film_test.rs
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

//! A film from start to end, by the calls that programs make: memory objects, a decoder, a converter and syncpoints.

use std::time::{Duration, Instant};

use renegadecpu::mem::{Memory, Perm};

use super::*;

const FILM: &[u8] = include_bytes!("../../../../renegadevideo/tests/films/small.vp8.ivf");
const WIDTH: u32 = 176;
const HEIGHT: u32 = 144;
const PITCH: u32 = 192;

const SIZE: u32 = 0x10_0000;
/// Where things are in the only memory object.
const COMMANDS: u32 = 0;
const SETUP: u32 = 0x1000;
const CONFIG: u32 = 0x2000;
const STREAM: u32 = 0x1_0000;
const LUMA: u32 = 0x4_0000;
const CHROMA: u32 = 0x5_0000;
const OUTPUT: u32 = 0x8_0000;
const GUEST: u64 = 0x1000_0000;

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|w| w.to_le_bytes()).collect()
}

struct Program {
    nv: Nv,
    memory: Arc<Memory>,
    object: u32,
}

impl Program {
    fn new() -> Program {
        let memory = Arc::new(Memory::new());
        memory.map(GUEST, SIZE as u64, Perm::RW, 0).unwrap();
        let mut nv = Nv::new(Gpu::new(Some(memory.clone()), Arc::new(crate::alarm::Alarm::new())));
        let mut create = Arguments(words(&[SIZE, 0]));
        assert_eq!(nv.map_command(1, &mut create), 0);
        let object = create.get(4);
        let give = [object, 0, 0, 0x1000, 0, 0, GUEST as u32, (GUEST >> 32) as u32];
        assert_eq!(nv.map_command(4, &mut Arguments(words(&give))), 0);
        Program { nv, memory, object }
    }

    fn put(&self, at: u32, data: &[u8]) {
        self.memory.write_forced(GUEST + at as u64, data).unwrap();
    }

    /// Opens a device, and gives its syncpoint and where it sees the memory object.
    fn open(&mut self, path: &str) -> (u32, u32) {
        let fd = self.nv.open(path).unwrap();
        let Some(Device::Video(id)) = self.nv.device(fd) else { panic!("{path} is something else") };
        let mut map = Arguments(words(&[1, 0, 0, self.object, 0]));
        assert_eq!(self.nv.video_command(id, 9, &mut map), 0);
        (id, map.get(16))
    }

    /// Writes registers of a device, which starts it, and waits until it is done.
    fn run(&mut self, id: u32, registers: &[(u32, u32)]) {
        let list: Vec<u32> = registers.iter().flat_map(|&(m, v)| [1 << 28 | 0x10 << 16 | 2, m / 4, v]).collect();
        self.put(COMMANDS, &words(&list));
        // One list, one syncpoint and one fence.
        let submission = [1, 0, 1, 1, self.object, COMMANDS, list.len() as u32, id, 1, 0, 0, 0, 0];
        let mut a = Arguments(words(&submission));
        assert_eq!(self.nv.video_command(id, 1, &mut a), 0);
        let (target, start) = (a.get(48), Instant::now());
        while !self.nv.gpu.reached(id, target) {
            assert!(start.elapsed() < Duration::from_secs(20), "the film never got done");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn a_program_shows_a_film() {
    let mut program = Program::new();
    let (decoder, seen) = program.open("/dev/nvhost-nvdec");
    let (converter, also_seen) = program.open("/dev/nvhost-vic");
    assert_eq!(seen, also_seen);
    let place = |at: u32| (seen + at) >> 8;

    // The first picture of the film, which stands for itself.
    let size = u32::from_le_bytes(FILM[32..36].try_into().unwrap()) as usize;
    let frame = &FILM[44..44 + size];
    let start = u32::from_le_bytes([frame[0], frame[1], frame[2], 0]);
    let stream = &frame[10..];
    program.put(STREAM, stream);
    let mut setup = vec![0; 0x400];
    let mut put = |at: usize, v: u32| setup[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(0x38, WIDTH | HEIGHT << 16);
    put(0x3c, 1 | (start >> 1 & 7) << 8);
    put(0x40, start >> 5);
    put(0x48, stream.len() as u32);
    put(0x4c, PITCH / 16);
    program.put(SETUP, &setup);
    let registers = [(0x200, 5), (0x404, place(SETUP)), (0x408, place(STREAM)), (0x43c, place(LUMA)), (0x480, place(CHROMA))];
    program.run(decoder, &[&registers[..], &[(0x300, 0x100)]].concat());

    // Then its colors, in a picture with lines instead of blocks.
    let mut config = vec![0; 0x610];
    let mut put = |at: usize, v: u32| config[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let (right, bottom) = (WIDTH - 1, HEIGHT - 1);
    put(0x18, right << 16);
    put(0x1c, bottom << 16);
    put(0x20, 31);
    (0x24..0x30).step_by(4).for_each(|at| put(at, right | bottom << 14));
    put(0x90, 1);
    put(0x90 + 0x24, right << 16);
    put(0x90 + 0x2c, bottom << 16);
    put(0x90 + 0x30, right << 16);
    put(0x90 + 0x34, bottom << 16);
    put(0x90 + 0x40, 68 | 1 << 11 | 1 << 15);
    put(0x90 + 0x44, right | bottom << 14);
    put(0x90 + 0x48, right | bottom << 14);
    put(0x90 + 0x4c, (WIDTH / 2 - 1) | (HEIGHT / 2 - 1) << 14);
    program.put(CONFIG, &config);
    let registers = [(0x400, place(LUMA)), (0x404, place(CHROMA)), (0x708, place(CONFIG)), (0x720, place(OUTPUT)), (0x300, 1)];
    program.run(converter, &registers);

    // The test picture has bars of all bright colors.
    let mut pixels = vec![0; (WIDTH * HEIGHT * 4) as usize];
    program.memory.read_bytes(GUEST + OUTPUT as u64, &mut pixels).unwrap();
    let count = |is: fn([u8; 3]) -> bool| pixels.chunks(4).filter(|p| is([p[0], p[1], p[2]])).count();
    let red = count(|[r, g, b]| r > 180 && g < 90 && b < 90);
    let green = count(|[r, g, b]| r < 90 && g > 180 && b < 90);
    let blue = count(|[r, g, b]| r < 90 && g < 90 && b > 180);
    assert!([red, green, blue].iter().all(|&c| c > 200), "{red} red, {green} green, {blue} blue");
    assert!(pixels.chunks(4).all(|p| p[3] == 255));
}

#[test]
fn the_gpu_waits_for_a_film() {
    let mut program = Program::new();
    let (id, _) = program.open("/dev/nvhost-vic");
    // Nothing was sent, so nothing is late, and work that never comes does not stop the GPU for good.
    program.nv.gpu.set_film(id, true);
    program.nv.gpu.wait(id, 0);
    assert!(!program.nv.gpu.is_busy());
    program.nv.gpu.wait(id, 1);
    let progress = program.nv.gpu.share().1;
    std::thread::sleep(Duration::from_millis(30));
    assert!(program.nv.gpu.is_busy());
    progress.finish_film(&[(id, 1)]);
    let start = Instant::now();
    while program.nv.gpu.is_busy() {
        assert!(start.elapsed() < Duration::from_millis(400));
        std::thread::yield_now();
    }
}
