// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/examples/bench.rs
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

//! Guest speed of the interpreter and the JIT: `cargo run --release --example bench`.

#[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
fn main() {
    use renegadecpu::mem::{Memory, Perm};
    use renegadecpu::{interp, jit::Jit, Cpu, Stop};
    use std::time::Instant;

    let code = include_bytes!("../tests/guest/bench.bin");
    let run = |name: &str, rounds: u64, engine: &mut dyn FnMut(&mut Cpu, &mut Memory) -> Option<Stop>| {
        let mut mem = Memory::new();
        mem.map(0x1000, 0x1000, Perm::RX, 0).unwrap();
        mem.write_forced(0x1000, code).unwrap();
        mem.map(0x10000, 0x2000, Perm::RW, 0).unwrap();
        let mut cpu = Cpu::new(|| 0);
        (cpu.pc, cpu.x[0], cpu.x[28]) = (0x1000, rounds, 0x10000);
        let start = Instant::now();
        assert_eq!(engine(&mut cpu, &mut mem), Some(Stop::Svc(0)));
        let instructions = rounds * (1024 * 6 + 8);
        let mips = instructions as f64 / start.elapsed().as_secs_f64() / 1e6;
        println!("{name}: {mips:.0} million guest instructions per second (result {:x})", cpu.x[0]);
    };
    run("interpreter", 20_000, &mut |c, m| interp::run(c, m, u64::MAX));
    let mut jit = Jit::new().unwrap();
    run("jit (same work)", 20_000, &mut |c, m| jit.run(c, m, u64::MAX));
    run("jit", 400_000, &mut |c, m| jit.run(c, m, u64::MAX));
}

#[cfg(not(all(target_arch = "x86_64", any(windows, target_os = "linux"))))]
fn main() {
    println!("there is no JIT for this host yet");
}
