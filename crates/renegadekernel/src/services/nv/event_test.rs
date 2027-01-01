// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/nv/event_test.rs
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

//! The events of the host controller, which programs wait for until the GPU gets somewhere.

use super::*;

/// The event of a slot, and whether it is on.
fn asked(p: &mut Process, fd: u32, number: u32) -> (Object, bool) {
    let event = event(p, fd, number).unwrap();
    let Object::Event(i) = event else { panic!("something else than an event") };
    (event, p.events[i])
}

#[test]
fn a_slot_has_one_event_for_all_syncpoints() {
    let mut p = Process::new(crate::EngineKind::Interpreter, crate::Width::Large).unwrap();
    let fd = p.system.nv.open("/dev/nvhost-ctrl").unwrap();
    let wait = |p: &mut Process, id: u32| {
        let mut a = Arguments([id, 1, 1000, 0].iter().flat_map(|v: &u32| v.to_le_bytes()).collect());
        let value = p.system.nv.gpu.value(id) + 1;
        a.set(4, value);
        assert_eq!(p.system.nv.control_command(0x1d, &mut a), TIMEOUT);
        a.get(12)
    };
    let first = wait(&mut p, 3);
    let (event, is_on) = asked(&mut p, fd, first);
    assert!(!is_on);
    p.system.nv.gpu.increment(3);
    assert_eq!(p.system.nv.finished(), [event]);
    // A film has a syncpoint of its own, and then it is the turn of the first one again.
    for id in [7, 3, 7] {
        let number = wait(&mut p, id);
        assert_eq!(asked(&mut p, fd, number).0, event);
        p.system.nv.gpu.increment(id);
        assert_eq!(p.system.nv.finished(), [event], "syncpoint {id}");
    }
}

#[test]
fn an_event_that_is_asked_for_late_is_on() {
    let mut p = Process::new(crate::EngineKind::Interpreter, crate::Width::Large).unwrap();
    let fd = p.system.nv.open("/dev/nvhost-ctrl").unwrap();
    let mut a = Arguments([5u32, 1, 1000, 0].iter().flat_map(|v| v.to_le_bytes()).collect());
    assert_eq!(p.system.nv.control_command(0x1d, &mut a), TIMEOUT);
    p.system.nv.gpu.increment(5);
    assert!(p.system.nv.finished().is_empty());
    assert!(asked(&mut p, fd, a.get(12)).1);
}
