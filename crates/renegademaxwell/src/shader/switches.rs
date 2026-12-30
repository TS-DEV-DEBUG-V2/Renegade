// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/switches.rs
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

//! Jumps to places that are only known while a program runs, which is what becomes of a `switch`. The places are in a
//! table among the constants, which cannot be seen here. But whatever nothing else leads to can only be one of them.

use std::collections::BTreeSet;

use super::{bits, condition, is_code, Return, Step, Translator, ALWAYS, EXIT, HEADER_SIZE};

/// The word after the one at `at` that is an instruction.
fn after(at: usize) -> usize {
    if is_code(at + 1) { at + 1 } else { at + 2 }
}

/// Places behind the jump at `at` where nothing comes from above, up to where all cases meet.
pub(super) fn cases(words: &[u64], at: usize, places: &[(Return, usize)], known: &BTreeSet<usize>) -> Vec<usize> {
    // Programs end with a jump to itself. Behind it are others.
    let is_last = |&i: &usize| is_code(i) && matches!(Step::new(words[i], i), Step::Jump(to) if to == i);
    let whole = (at + 1..words.len()).find(is_last).unwrap_or(words.len());
    let end = places.last().map(|p| p.1).filter(|&end| end > at).unwrap_or(whole).min(whole);
    let never_goes_on = |at: usize| {
        condition(words[at]) == ALWAYS
            && matches!(Step::new(words[at], at), Step::Jump(_) | Step::Pop(_) | Step::Return | Step::Exit | Step::Switch)
    };
    let first = std::iter::once(at);
    let ends = first.chain((at + 1..end).filter(|&i| is_code(i) && never_goes_on(i)));
    // After the last exit there can be anything.
    let is_program = |i: &usize| *i < end && words[*i] != 0 && !matches!(Step::new(words[*i], *i), Step::Jump(to) if to == *i);
    ends.map(after).filter(is_program).filter(|i| !known.contains(i)).collect()
}

impl Translator<'_> {
    /// Goes to where a register says, counted from the instruction at `at`.
    pub(super) fn emit_switch(&mut self, w: u64, at: usize, places: &[usize], condition: &str, otherwise: Option<usize>) {
        let first = HEADER_SIZE / 8;
        let offset = (bits(w, 20, 24) << 8) as i32 >> 8;
        let from = (at as i32 + 1) * 8 + offset;
        let x = self.reg(bits(w, 8, 8));
        self.emit(format_args!("if ({condition}) {{ pc = u32(bitcast<i32>({x}) + {from}i) / 8u;"));
        self.emit(format_args!("if ((pc - {first}u) % 4u == 0u) {{ pc += 1u; }}"));
        // Nothing would ever happen again anywhere else.
        let all: Vec<String> = places.iter().map(|p| format!("pc != {p}u")).collect();
        if all.is_empty() {
            self.emit(format_args!("{EXIT}"));
        } else {
            // Not a `switch`, which the compiler of DirectX gets wrong if there is a way out in it.
            self.emit(format_args!("if ({}) {{ {EXIT} }}", all.join(" && ")));
        }
        self.emit(format_args!("}}"));
        if let Some(otherwise) = otherwise {
            self.emit(format_args!("else {{ pc = {otherwise}u; }}"));
        }
    }
}
