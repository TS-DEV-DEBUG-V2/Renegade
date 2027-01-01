// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/tests/parts/later.rs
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

//! Results that come back while the GPU goes on, and what programs are told about them.

use super::jobs::*;
use super::*;

/// Looks at a buffer whenever the program is told something.
struct Watcher<'a> {
    machine: &'a mut Machine,
    told: Vec<(u32, u32)>,
}

impl Host for Watcher<'_> {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.machine.read(at, out)
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        self.machine.write(at, data);
        true
    }

    fn increment_syncpoint(&mut self, id: u32) {
        let second = self.machine.memory[BUFFER as usize + 4..][..4].try_into().unwrap();
        self.told.push((id, u32::from_le_bytes(second)));
    }

    fn time(&self) -> u64 {
        0
    }

    fn renderer(&mut self) -> Option<&mut dyn Renderer> {
        Some(self.machine.renderer.as_mut())
    }
}

/// Whoever hears that work is done finds its results, and hears it in the right order.
#[test]
fn signals_come_after_results() {
    let Some(mut m) = machine() else { return };
    let mut channel = Channel::default();
    let mut code = start();
    code.extend([0xeedc_2000_0007_0000 | 2 << 8 | 8, EXIT]);
    m.write(BUFFER, &[9; 0x100]);
    launch_on(&mut channel, &mut m, &code, [1, 1, 1], &[], false);
    let mut watcher = Watcher { machine: &mut m, told: Vec::new() };
    channel.end(&mut watcher, 5);
    channel.end(&mut watcher, 6);
    assert!(channel.is_waiting() && watcher.told.is_empty(), "nobody hears of it before the results are there");
    channel.complete_until(&mut watcher, &|| true);
    assert!(channel.is_waiting() && watcher.told.is_empty(), "other work comes first");
    channel.complete(&mut watcher);
    assert!(!channel.is_waiting());
    assert_eq!(watcher.told, [(5, 1), (6, 1)]);

    // The same buffer again, while its first results are still on their way.
    m.write(BUFFER, &[9; 0x100]);
    launch_on(&mut channel, &mut m, &code, [1, 1, 1], &[], false);
    let mut watcher = Watcher { machine: &mut m, told: Vec::new() };
    channel.end(&mut watcher, 7);
    launch_on(&mut channel, &mut m, &code, [1, 1, 1], &[], false);
    let mut watcher = Watcher { machine: &mut m, told: Vec::new() };
    channel.end(&mut watcher, 8);
    channel.complete_until(&mut watcher, &|| false);
    assert_eq!(watcher.told.last(), Some(&(8, 1)));
}

/// A program that writes next to results which are on their way is not waited for, and loses nothing.
#[test]
fn writes_go_over_results_on_their_way() {
    let Some(mut m) = machine() else { return };
    let mut channel = Channel::default();
    let mut code = start();
    code.extend([0xeedc_2000_0007_0000 | 2 << 8 | 8, EXIT]);
    m.write(BUFFER, &[9; 0x100]);
    launch_on(&mut channel, &mut m, &code, [1, 1, 1], &[], false);
    channel.end(&mut Watcher { machine: &mut m, told: Vec::new() }, 5);
    for turn in 1..4u8 {
        // One next to the result, and one that the shader wrote before and will write again.
        m.write(BUFFER + 16 * turn as u64, &[turn; 8]);
        m.write(BUFFER + 4, &[3; 4]);
        launch_on(&mut channel, &mut m, &code, [1, 1, 1], &[], false);
        assert!(channel.is_waiting(), "nobody waited in turn {turn}");
        channel.end(&mut Watcher { machine: &mut m, told: Vec::new() }, 5 + turn as u32);
    }
    channel.complete(&mut Watcher { machine: &mut m, told: Vec::new() });
    let memory = m.memory[BUFFER as usize..][..0x100].to_vec();
    assert_eq!(memory[4..8], [1, 0, 0, 0]);
    for turn in 1..4u8 {
        assert_eq!(memory[16 * turn as usize..][..12], [turn, turn, turn, turn, turn, turn, turn, turn, 9, 9, 9, 9]);
    }
    // The renderer has the same.
    let back = m.renderer.storage(&[(m.locate(BUFFER).unwrap(), 0x100)]);
    assert_eq!(back[0].as_deref(), Some(&memory[..]));
}
