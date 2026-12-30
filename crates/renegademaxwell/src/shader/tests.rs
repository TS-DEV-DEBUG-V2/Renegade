// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/tests.rs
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

//! Checks that what comes out of translated programs is something that the host takes.

use super::*;

pub(super) fn check(wgsl: &str) {
    let module = naga::front::wgsl::parse_str(wgsl).unwrap_or_else(|e| panic!("{}\n{wgsl}", e.emit_to_string(wgsl)));
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let flags = ValidationFlags::all() - ValidationFlags::CONTROL_FLOW_UNIFORMITY;
    let result = Validator::new(flags, Capabilities::all()).validate(&module);
    result.unwrap_or_else(|e| panic!("{}\n{wgsl}", e.emit_to_string(wgsl)));
}

/// Every way to use every sort of texture has to be something that the host takes.
#[test]
fn all_ways_to_sample_are_valid() {
    use Shape::*;
    let handle = Handle { buffer: None, word: 0, sampler: None };
    let mut count = 0;
    for shape in [Flat, Layers, Cube, CubeLayers, Volume] {
        for sampling in [Sampling::None, Sampling::Plain, Sampling::Compare] {
            let actions: &[Action] = match sampling {
                Sampling::None => &[Action::Fetch, Action::Size],
                _ => &[
                    Action::Auto,
                    Action::Level,
                    Action::Bias,
                    Action::Slope,
                    Action::Size,
                    Action::Gather(0),
                    Action::Gather(3),
                ],
            };
            for &action in actions {
                // What the hardware does not have.
                let is_gather = matches!(action, Action::Gather(_));
                if shape.is_cube() && action == Action::Fetch || shape == Volume && is_gather {
                    continue;
                }
                for has_offset in [false, true] {
                    for kind in [Kind::Float, Kind::Depth, Kind::Sint, Kind::Uint] {
                        if shape == Volume && kind == Kind::Depth {
                            continue;
                        }
                        let shader = Shader {
                            body: EXIT.into(),
                            textures: vec![Texture { handle, shape, sampling }],
                            samples: vec![Sample { texture: 0, action, has_offset }],
                            ..Default::default()
                        };
                        let other = Shader { body: EXIT.into(), ..Default::default() };
                        let purpose = Purpose { textures: vec![kind], ..Default::default() };
                        check(&link(&other, &shader, &purpose).wgsl);
                        // Without neighbors on the screen there is no level to find.
                        if !matches!(action, Action::Auto | Action::Bias) {
                            check(&link(&shader, &other, &purpose).wgsl);
                        }
                        count += 1;
                    }
                }
            }
        }
    }
    assert!(count > 400, "{count}");
}

/// Moves of a constant to a register, to be found again behind jumps.
#[test]
fn constants_are_followed_through_jumps() {
    const EXIT_PROGRAM: u64 = 0xe300_0000_0007_000f;
    // r4 = c0[1], maybe only if the first predicate is true.
    let load = |word: u64, guard: u64| 0x4c98_0780_0000_0000 | word << 20 | guard << 16 | 4;
    let sample = 0xdeb8u64 << 48 | 0xf << 31 | 2 << 28 | 4 << 20 | 7 << 16 | 8 << 8;
    let place = |i: u64| (i + i / 3 + 1) * 8;
    let jump = |from: u64, to: u64, guard: u64| {
        0xe240_0000_0000_000f | guard << 16 | ((place(to) as i64 - place(from) as i64 - 8) as u64 & 0xff_ffff) << 20
    };
    let run = |code: &[u64]| {
        let mut words = vec![0u64; HEADER_SIZE / 8];
        for three in code.chunks(3) {
            words.push(0);
            words.extend_from_slice(three);
        }
        translate(Stage::Fragment, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>())
    };
    const NOTHING: u64 = 0x50b0_0000_0007_0f00;
    // Over a jump, and in a loop that leaves the register alone.
    let found = run(&[load(1, 7), jump(1, 3, 0), NOTHING, sample, EXIT_PROGRAM]).unwrap();
    assert_eq!(found.textures[0].handle, Handle { buffer: Some(0), word: 1, sampler: None });
    assert!(run(&[load(1, 7), sample, NOTHING, jump(3, 1, 0), EXIT_PROGRAM]).is_ok());
    // Not if it depends on something which constant it is.
    assert!(run(&[load(1, 7), load(2, 0), sample, EXIT_PROGRAM]).is_err());
    assert!(run(&[load(1, 7), jump(1, 3, 0), load(2, 7), sample, EXIT_PROGRAM]).is_err());
    assert!(run(&[load(1, 7), sample, load(2, 7), jump(3, 1, 0), EXIT_PROGRAM]).is_err());
}

/// Functions that are called twice, and a return that was prepared.
#[test]
fn functions_return_to_their_callers() {
    const EXIT_PROGRAM: u64 = 0xe300_0000_0007_000f;
    const RETURN: u64 = 0xe320_0000_0007_000f;
    const NOTHING: u64 = 0x50b0_0000_0007_0f00;
    let place = |i: u64| (i + i / 3 + 1) * 8;
    let go = |kind: u64, from: u64, to: u64| {
        kind << 48 | 0x7_000f | ((place(to) as i64 - place(from) as i64 - 8) as u64 & 0xff_ffff) << 20
    };
    let run = |code: &[u64]| {
        let mut words = vec![0u64; HEADER_SIZE / 8];
        for three in code.chunks(3) {
            words.push(0);
            words.extend_from_slice(three);
        }
        translate(Stage::Vertex, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>())
    };
    let valid = |code: &[u64]| {
        let vertex = run(code).unwrap();
        let other = Shader { body: EXIT.into(), ..Default::default() };
        let wgsl = link(&vertex, &other, &Purpose::default()).wgsl;
        check(&wgsl);
        wgsl
    };
    let twice = [go(0xe260, 0, 4), NOTHING, go(0xe260, 2, 4), EXIT_PROGRAM, NOTHING, RETURN];
    // Words are counted with the header and what tells the hardware how to schedule.
    let wgsl = valid(&twice);
    for after in [1, 3] {
        let word = HEADER_SIZE as u64 / 8 + place(after) / 8;
        assert!(wgsl.contains(&format!("= {word}u; depth += 1u;")), "{wgsl}");
    }
    valid(&[go(0xe270, 0, 3), NOTHING, RETURN, EXIT_PROGRAM]);
}
