// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/macros.rs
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

//! Macros: small programs in the 3D engine that turn one method into many.

use crate::Registers;

#[derive(Clone, Default)]
pub struct Macros {
    code: Vec<u32>,
    code_at: usize,
    starts: Vec<usize>,
    start_at: usize,
    /// The macro being called, and its parameters so far.
    call: Option<(usize, Vec<u32>)>,
    /// Room for the parameters of the next one.
    spare: Vec<u32>,
}

/// More steps than any real macro takes.
const MAX_STEPS: usize = 1 << 20;
const MAX_CODE: usize = 0x1000;
const MACROS: usize = 0x80;

fn put<T: Copy + Default>(list: &mut Vec<T>, at: usize, limit: usize, value: T) {
    if at < limit {
        list.resize(list.len().max(at + 1), T::default());
        list[at] = value;
    }
}

impl Macros {
    /// Takes the methods that upload macros.
    pub fn upload(&mut self, method: usize, value: u32) {
        match method {
            0x45 => self.code_at = value as usize,
            0x46 => {
                put(&mut self.code, self.code_at, MAX_CODE, value);
                self.code_at = self.code_at.wrapping_add(1);
            }
            0x47 => self.start_at = value as usize,
            0x48 => {
                put(&mut self.starts, self.start_at, MACROS, value as usize);
                self.start_at = self.start_at.wrapping_add(1);
            }
            _ => {}
        }
    }

    /// Takes a parameter. An even method also starts a call.
    pub fn parameter(&mut self, method: usize, value: u32) {
        if method % 2 == 0 {
            let mut parameters = std::mem::take(&mut self.spare);
            parameters.clear();
            parameters.push(value);
            self.call = Some(((method - 0xe00) / 2 % MACROS, parameters));
        } else if let Some((_, parameters)) = &mut self.call {
            parameters.push(value);
        }
    }

    pub fn is_calling(&self) -> bool {
        self.call.is_some()
    }

    /// How many parameters the call has so far.
    pub fn parameters(&self) -> usize {
        self.call.as_ref().map_or(0, |c| c.1.len())
    }

    /// Takes back the room for parameters.
    pub fn done(&mut self, parameters: Vec<u32>) {
        self.spare = parameters;
    }

    /// The call that is now complete, if there is one.
    pub fn take_call(&mut self) -> Option<(usize, Vec<u32>)> {
        self.call.take()
    }

    /// Runs a macro. Methods go to `send`, which may change the registers. `None` if the macro is bad.
    pub fn run(
        &self,
        (index, parameters): (usize, &[u32]),
        registers: &mut Box<Registers>,
        mut send: impl FnMut(&mut Box<Registers>, usize, u32),
    ) -> Option<()> {
        let mut parameters = parameters.iter().copied();
        let mut r = [0u32; 8];
        r[1] = parameters.next().unwrap_or(0);
        let mut pc = *self.starts.get(index)?;
        let (mut method, mut increment) = (0usize, 0usize);
        let mut carry = false;
        // Where a branch goes once the instruction after it is done, and whether the macro ends then.
        let (mut target, mut ending) = (None, false);
        for _ in 0..MAX_STEPS {
            let op = *self.code.get(pc)?;
            let here = pc;
            let after_branch = target.is_some();
            pc = target.take().unwrap_or(pc + 1);
            let last = ending;
            // Ends after one more instruction. This does not count right after a branch or on one that is taken.
            ending = op >> 7 & 1 != 0 && !after_branch;
            let (a, b) = (r[(op >> 11 & 7) as usize], r[(op >> 14 & 7) as usize]);
            let immediate = op as i32 >> 14;
            let mask = ((1u64 << (op >> 22 & 31)) - 1) as u32;
            let (from, to) = (op >> 17 & 31, op >> 27);
            if op & 7 == 7 {
                // Branch if zero or not, maybe without running the next instruction first.
                let taken = (a != 0) == (op >> 4 & 1 != 0);
                if taken {
                    ending = false;
                    let there = usize::try_from(here as i64 + immediate as i64).ok()?;
                    if op >> 5 & 1 != 0 {
                        pc = there;
                    } else {
                        target = Some(there);
                    }
                }
            } else {
                let result = match op & 7 {
                    0 => alu(op >> 17 & 31, a, b, &mut carry)?,
                    1 => a.wrapping_add(immediate as u32),
                    2 => a & !(mask.wrapping_shl(to)) | (b >> from & mask) << to,
                    3 => (b.checked_shr(a).unwrap_or(0) & mask) << to,
                    4 => (b >> from & mask).checked_shl(a).unwrap_or(0),
                    5 => registers.get(a.wrapping_add(immediate as u32) as usize).copied().unwrap_or(0),
                    _ => return None,
                };
                let dst = (op >> 8 & 7) as usize;
                let mut fetch = || parameters.next().unwrap_or(0);
                let mut set = None;
                let mut sent = None;
                r[dst] = match op >> 4 & 7 {
                    0 => fetch(),
                    1 => result,
                    2 => {
                        set = Some(result);
                        result
                    }
                    3 => {
                        sent = Some(result);
                        fetch()
                    }
                    4 => {
                        sent = Some(result);
                        result
                    }
                    5 => {
                        set = Some(result);
                        fetch()
                    }
                    6 => {
                        set = Some(result);
                        sent = Some(fetch());
                        result
                    }
                    _ => {
                        set = Some(result);
                        sent = Some(result >> 12 & 0x3f);
                        result
                    }
                };
                r[0] = 0;
                if let Some(v) = set {
                    (method, increment) = ((v & 0xfff) as usize, (v >> 12 & 0x3f) as usize);
                }
                if let Some(v) = sent {
                    send(registers, method, v);
                    method = (method + increment) & 0xfff;
                }
            }
            if last {
                return Some(());
            }
        }
        None
    }
}

fn alu(op: u32, a: u32, b: u32, carry: &mut bool) -> Option<u32> {
    let mut wide = |v: u64| {
        *carry = v >> 32 & 1 != 0;
        v as u32
    };
    let (x, y) = (a as u64, b as u64);
    Some(match op {
        0 => wide(x + y),
        1 => {
            let c = *carry as u64;
            *carry = (x + y + c) >> 32 != 0;
            (x + y + c) as u32
        }
        // For subtractions the flag means that nothing was borrowed.
        2 => wide(x + (!b) as u64 + 1),
        3 => {
            let v = x + (!b) as u64 + *carry as u64;
            *carry = v >> 32 != 0;
            v as u32
        }
        8 => a ^ b,
        9 => a | b,
        10 => a & b,
        11 => a & !b,
        12 => !(a & b),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXIT: u32 = 1 << 7;

    /// `dst = a + immediate`, with what happens to the result.
    fn add(result: u32, dst: u32, a: u32, immediate: i32) -> u32 {
        1 | result << 4 | dst << 8 | a << 11 | (immediate as u32) << 14
    }

    #[test]
    fn exits_only_where_no_branch_is_taken() {
        let mut m = Macros::default();
        let branch = |a: u32, by: i32| 7 | 1 << 4 | a << 11 | (by as u32) << 14;
        let code = [
            add(2, 2, 0, 0x100),
            add(1, 1, 1, -1),
            // Goes back until r1 is zero, always running the next instruction, and only then ends.
            branch(1, -1) | EXIT,
            add(4, 0, 1, 0) | EXIT,
            add(4, 0, 0, 99),
        ];
        m.upload(0x45, 0);
        code.iter().for_each(|&c| m.upload(0x46, c));
        m.upload(0x47, 0);
        m.upload(0x48, 0);
        m.parameter(0xe00, 3);
        let call = m.take_call().unwrap();
        let mut sent = Vec::new();
        m.run((call.0, &call.1), &mut vec![0; 0x2000].into_boxed_slice(), |_, _, value| sent.push(value)).unwrap();
        assert_eq!(sent, [2, 1, 0]);
    }

    #[test]
    fn loops_and_sends() {
        let mut m = Macros::default();
        let code = [
            // Methods from 0x100, one after the other.
            add(5, 2, 0, 0x1100),
            // Send each parameter while counting the first one down.
            add(1, 1, 1, -1),
            7 | 1 << 4 | 1 << 11 | (-1i32 as u32) << 14,
            add(3, 2, 2, 0),
            add(1, 3, 0, 0) | EXIT,
            add(4, 0, 0, 7),
        ];
        m.upload(0x45, 0);
        code.iter().for_each(|&c| m.upload(0x46, c));
        m.upload(0x47, 2);
        m.upload(0x48, 0);
        m.parameter(0xe04, 3);
        [10, 20, 30].iter().for_each(|&p| m.parameter(0xe05, p));
        let call = m.take_call().unwrap();
        let mut sent = Vec::new();
        m.run((call.0, &call.1), &mut vec![0; 0x2000].into_boxed_slice(), |_, method, value| sent.push((method, value))).unwrap();
        assert_eq!(sent, [(0x100, 10), (0x101, 20), (0x102, 30), (0x103, 7)]);
    }
}
