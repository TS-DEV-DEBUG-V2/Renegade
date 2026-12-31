// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/cheats/machine.rs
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

//! The small machine that cheats run on. It has sixteen registers, which start at zero each time.

use super::{Cheat, Condition, Math, Operation, Region, To, Value};

/// What cheats can reach.
pub trait World {
    /// Where a part of memory starts.
    fn start(&self, region: Region) -> u64;
    /// Reads up to eight bytes. `None` where there is no memory.
    fn read(&self, at: u64, width: u8) -> Option<u64>;
    fn write(&mut self, at: u64, width: u8, value: u64);
    /// The buttons that are held.
    fn buttons(&self) -> u64;
}

/// What stays from one time to the next.
pub struct Machine {
    shared: [u64; 0x80],
}

/// A cheat that never ends must not stop everything else.
const MOST_STEPS: usize = 1 << 16;

fn cut(value: u64, width: u8) -> u64 {
    if width >= 8 { value } else { value & ((1 << (width * 8)) - 1) }
}

fn holds(compare: u8, left: u64, right: u64) -> bool {
    match compare {
        1 => left > right,
        2 => left >= right,
        3 => left < right,
        4 => left <= right,
        5 => left == right,
        6 => left != right,
        _ => false,
    }
}

fn place(world: &dyn World, registers: &[u64; 16], to: &To) -> u64 {
    let start = to.region.map_or(0, |r| world.start(r));
    start.wrapping_add(to.register.map_or(0, |r| registers[r as usize])).wrapping_add(to.fixed)
}

fn find(world: &dyn World, registers: &[u64; 16], value: &Value, width: u8) -> u64 {
    let found = match value {
        Value::Fixed(value) => *value,
        Value::Register(r) => registers[*r as usize],
        Value::Memory(at) => world.read(place(world, registers, at), width).unwrap_or(0),
    };
    cut(found, width)
}

fn is_true(world: &dyn World, registers: &[u64; 16], condition: &Condition) -> bool {
    match condition {
        Condition::Buttons(wanted) => world.buttons() & *wanted as u64 == *wanted as u64,
        Condition::Memory { width, at, compare, value } => {
            let left = world.read(place(world, registers, at), *width);
            left.is_some_and(|left| holds(*compare, left, find(world, registers, value, *width)))
        }
        Condition::Register { width, compare, left, right } => {
            holds(*compare, cut(registers[*left as usize], *width), find(world, registers, right, *width))
        }
        Condition::Sum { width, compare, left, at } => {
            let from = registers[at[0] as usize].wrapping_add(registers[at[1] as usize]);
            let right = world.read(from, *width);
            right.is_some_and(|right| holds(*compare, cut(registers[*left as usize], *width), right))
        }
    }
}

fn calculate(math: Math, left: u64, right: u64, width: u8) -> u64 {
    let single = |f: fn(f32, f32) -> f32| f(f32::from_bits(left as u32), f32::from_bits(right as u32)).to_bits() as u64;
    let double = |f: fn(f64, f64) -> f64| f(f64::from_bits(left), f64::from_bits(right)).to_bits();
    let is_double = width == 8;
    match math {
        Math::Add => left.wrapping_add(right),
        Math::Subtract => left.wrapping_sub(right),
        Math::Multiply => left.wrapping_mul(right),
        Math::Left => left.checked_shl(right as u32).unwrap_or(0),
        Math::Right => left.checked_shr(right as u32).unwrap_or(0),
        Math::And => left & right,
        Math::Or => left | right,
        Math::Not => !left,
        Math::Xor => left ^ right,
        Math::Copy => left,
        Math::FloatAdd => if is_double { double(|a, b| a + b) } else { single(|a, b| a + b) },
        Math::FloatSubtract => if is_double { double(|a, b| a - b) } else { single(|a, b| a - b) },
        Math::FloatMultiply => if is_double { double(|a, b| a * b) } else { single(|a, b| a * b) },
        Math::FloatDivide => if is_double { double(|a, b| a / b) } else { single(|a, b| a / b) },
    }
}

/// The place after the end of what starts before `at`, or after its else if that counts.
fn skip(operations: &[Operation], mut at: usize, stops_at_else: bool) -> usize {
    let mut depth = 0;
    while let Some(one) = operations.get(at) {
        at += 1;
        match one {
            Operation::If(..) => depth += 1,
            Operation::Else if depth == 0 && stops_at_else => return at,
            Operation::End if depth == 0 => return at,
            Operation::End => depth -= 1,
            _ => {}
        }
    }
    at
}

impl Machine {
    pub fn new() -> Machine {
        Machine { shared: [0; 0x80] }
    }

    /// Runs a cheat once. Returns `false` if it did not come to an end.
    pub fn run(&mut self, cheat: &Cheat, world: &mut dyn World) -> bool {
        let operations = &cheat.operations;
        let (mut registers, mut kept) = ([0u64; 16], [0u64; 16]);
        let mut loops: Vec<(usize, u8)> = Vec::new();
        let mut at = 0;
        for _ in 0..MOST_STEPS {
            let Some(one) = operations.get(at) else { return true };
            at += 1;
            match one {
                Operation::Store { width, to, value, then } => {
                    let value = find(world, &registers, value, *width);
                    world.write(place(world, &registers, to), *width, value);
                    if let Some(r) = to.register {
                        registers[r as usize] = registers[r as usize].wrapping_add(*then as u64);
                    }
                }
                Operation::StoreBy { width, to, by, value, then } => {
                    let value = find(world, &registers, value, *width);
                    let place = place(world, &registers, to).wrapping_add(registers[*by as usize]);
                    world.write(place, *width, value);
                    if let Some(r) = to.register {
                        registers[r as usize] = registers[r as usize].wrapping_add(*then as u64);
                    }
                }
                Operation::If(condition) => {
                    if !is_true(world, &registers, condition) {
                        at = skip(operations, at, true);
                    }
                }
                // Only what was done can get here.
                Operation::Else => at = skip(operations, at, false),
                Operation::End => {}
                Operation::Loop(register, times) => {
                    registers[*register as usize] = *times as u64;
                    loops.push((at, *register));
                }
                Operation::Again => {
                    let Some(&(start, register)) = loops.last() else { continue };
                    let left = &mut registers[register as usize];
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        loops.pop();
                    } else {
                        at = start;
                    }
                }
                Operation::Set(register, value) => registers[*register as usize] = *value,
                Operation::Load { width, into, from } => {
                    // Where there is nothing, what was there before stays.
                    if let Some(value) = world.read(place(world, &registers, from), *width) {
                        registers[*into as usize] = value;
                    }
                }
                Operation::Math { width, into, math, left, right } => {
                    let left = cut(registers[*left as usize], *width);
                    let right = find(world, &registers, right, *width);
                    registers[*into as usize] = cut(calculate(*math, left, right, *width), *width);
                }
                Operation::Keep { how, into, from } => match how {
                    0 => registers[*into as usize] = kept[*from as usize],
                    1 => kept[*into as usize] = registers[*from as usize],
                    2 => kept[*into as usize] = 0,
                    _ => registers[*into as usize] = 0,
                },
                Operation::KeepAll { how, which } => {
                    for i in (0..16).filter(|i| which >> i & 1 != 0) {
                        match how {
                            0 => registers[i] = kept[i],
                            1 => kept[i] = registers[i],
                            2 => kept[i] = 0,
                            _ => registers[i] = 0,
                        }
                    }
                }
                Operation::Shared { place, writes, register } => {
                    let (shared, own) = (&mut self.shared[*place as usize], &mut registers[*register as usize]);
                    if *writes { *shared = *own } else { *own = *shared }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cheats::read;

    /// The program is at 0, and the heap at 0x80.
    struct Small(Vec<u8>, u64);

    impl World for Small {
        fn start(&self, region: Region) -> u64 {
            if region == Region::Main { 0 } else { 0x80 }
        }

        fn read(&self, at: u64, width: u8) -> Option<u64> {
            let bytes = self.0.get(at as usize..at as usize + width as usize)?;
            Some(bytes.iter().rev().fold(0, |all, &b| all << 8 | b as u64))
        }

        fn write(&mut self, at: u64, width: u8, value: u64) {
            if let Some(to) = self.0.get_mut(at as usize..at as usize + width as usize) {
                to.copy_from_slice(&value.to_le_bytes()[..width as usize]);
            }
        }

        fn buttons(&self) -> u64 {
            self.1
        }
    }

    fn run(code: &str, world: &mut Small) -> bool {
        let (cheats, wrong) = read(&format!("[one]\n{code}"));
        assert!(wrong.is_empty(), "{wrong:?}");
        Machine::new().run(&cheats[0], world)
    }

    #[test]
    fn pointers_are_followed() {
        let mut world = Small(vec![0; 256], 0);
        // At 0x10 of the program is where something on the heap is, and at 0x8 of that the number to change.
        world.write(0x10, 8, 0x90);
        assert!(run("580f0000 00000010\n780f0000 00000008\n640f0000 00000000 000003e7", &mut world));
        assert_eq!(world.read(0x98, 4), Some(999));
    }

    #[test]
    fn conditions_choose_what_is_done() {
        let code = "80000001\n01000000 00000001 00000007\n21000000\n01000000 00000001 00000009\n20000000\n01000000 00000002 00000003";
        for (buttons, expected) in [(1, 7), (3, 7), (2, 9)] {
            let mut world = Small(vec![0; 256], buttons);
            assert!(run(code, &mut world));
            assert_eq!((world.0[1], world.0[2]), (expected, 3), "with {buttons}");
        }
        // One inside of another that does not hold.
        let mut world = Small(vec![0; 256], 0);
        assert!(run("80000001\n80000000\n01000000 00000001 00000007\n20000000\n21000000\n01000000 00000004 00000005\n20000000", &mut world));
        assert_eq!((world.0[1], world.0[4]), (0, 5));
    }

    #[test]
    fn loops_fill_memory() {
        let mut world = Small(vec![0; 256], 0);
        let code = "400f0000 00000000 00000020\n30010000 00000004\n620f1000 00000000 0000abcd\n31010000";
        assert!(run(code, &mut world));
        assert_eq!(world.read(0x20, 8), Some(0xabcd_abcd_abcd_abcd));
        assert_eq!(world.read(0x28, 2), Some(0));
    }

    #[test]
    fn floats_and_shared_registers_work() {
        let mut world = Small(vec![0; 256], 0);
        let two = 2f32.to_bits();
        let code = format!("40010000 00000000 {two:08x}\n94c21100 {:08x}\nc3000852\nc3000053\na4340000", 3.5f32.to_bits());
        assert!(run(&code, &mut world));
        assert_eq!(world.read(0, 4), Some(7f32.to_bits() as u64));
    }

    #[test]
    fn memory_that_is_not_there_does_no_harm() {
        let mut world = Small(vec![0; 256], 0);
        assert!(run("580f0000 00005000\n01000000 00009999 00000001\n14050000 00009999 00000000\n01000000 00000001 00000001", &mut world));
        assert_eq!(world.0[1], 0);
    }
}
