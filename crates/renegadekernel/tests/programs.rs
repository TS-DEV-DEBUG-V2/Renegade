// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/tests/programs.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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

use std::time::Duration;

use renegadekernel::{End, EngineKind, Process};
use renegadeloader::data::Data;
use renegadeloader::{Addresses, Module, Npdm, Segment};

const LIMIT: Duration = Duration::from_secs(10);

fn run(engine: EngineKind) {
    let module = renegadeloader::load(include_bytes!("guest/threads.bin")).unwrap();
    let mut process = Process::homebrew(&module, std::env::temp_dir(), "sdmc:/threads.nro", engine).unwrap();
    let end = process.run(LIMIT);
    let output = String::from_utf8_lossy(&process.output);
    assert_eq!((end, output.as_ref()), (End::Exited, "Renegade says hello from 3 guest threads\n"));
}

#[test]
fn threads_on_the_best_engine() {
    run(EngineKind::Best);
}

#[test]
fn threads_on_the_interpreter() {
    run(EngineKind::Interpreter);
}

/// A title reads the data that it came with.
#[test]
fn titles_read_their_data() {
    const PAGE: usize = 0x1000;
    const TEXT: &[u8; 32] = b"Renegade read this from a romfs\n";
    let folder = std::env::temp_dir().join(format!("renegade-title-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("hello.txt"), TEXT).unwrap();
    let mut image = include_bytes!("guest/data.bin").to_vec();
    image.resize(3 * PAGE, 0);
    let segment = |i: usize| Segment { offset: i * PAGE, size: PAGE };
    let module = Module { image, text: segment(0), rodata: segment(1), data: segment(2), build_id: [0; 32] };
    let npdm = Npdm { program_id: 1, priority: 44, core: 0, stack_size: 0x1_0000, system_resource: 0, addresses: Addresses::Large };
    let start = |with_data: bool| {
        let mut process = Process::application(std::slice::from_ref(&module), &npdm, EngineKind::Best).unwrap();
        if with_data {
            process.set_data(Data::folder(&folder).unwrap());
        }
        let end = process.run(LIMIT);
        (end, std::mem::take(&mut process.output))
    };
    assert_eq!(start(true), (End::Exited, TEXT.to_vec()));
    assert!(matches!(start(false).0, End::Aborted { .. }));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A title with 32-bit code: threads, locks, memory, time and a service.
#[test]
fn titles_can_have_32_bit_code() {
    const PAGE: usize = 0x1000;
    let mut image = include_bytes!("guest/small.bin").to_vec();
    image.resize(image.len().next_multiple_of(PAGE), 0);
    let code = image.len() - PAGE;
    let segment = |offset, size| Segment { offset, size };
    let (text, rodata, data) = (segment(0, code), segment(code, 0), segment(code, PAGE));
    let module = Module { image, text, rodata, data, build_id: [0; 32] };
    for engine in [EngineKind::Best, EngineKind::Interpreter] {
        for addresses in [Addresses::Small, Addresses::SmallWithMoreHeap] {
            let npdm = Npdm { program_id: 1, priority: 44, core: 0, stack_size: 0x1_0000, system_resource: 0, addresses };
            let mut process = Process::application(std::slice::from_ref(&module), &npdm, engine).unwrap();
            let end = process.run(LIMIT);
            let output = String::from_utf8_lossy(&process.output);
            let expected = (End::Exited, "Renegade says hello from 32-bit code\n");
            assert_eq!((end, output.as_ref()), expected, "{engine:?}, {addresses:?}:\n{}", process.report().join("\n"));
        }
    }
}
