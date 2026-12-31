// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/cheats/read.rs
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

//! Reads cheats as they are written for consoles: a name in brackets, and below it words of eight hexadecimal digits.

use super::{Cheat, Condition, Math, Operation, Region, To, Value};

/// All cheats of a file, and what is wrong with those that cannot be used.
pub fn read(text: &str) -> (Vec<Cheat>, Vec<String>) {
    let mut parts: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let name = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')).or(line.strip_prefix('{').and_then(|l| l.strip_suffix('}')));
        match (name, parts.last_mut()) {
            // What is in braces is always on.
            (Some(name), _) => parts.push((name.trim().to_string(), Vec::new())),
            (None, Some(part)) => part.1.extend(line.split_whitespace()),
            // Anything above the first name is a remark.
            (None, None) => {}
        }
    }
    let always: Vec<String> = text.lines().filter_map(|l| Some(l.trim().strip_prefix('{')?.strip_suffix('}')?.trim().to_string())).collect();
    let (mut cheats, mut wrong) = (Vec::new(), Vec::new());
    for (name, words) in parts {
        // Some files have headings without any code.
        if words.is_empty() {
            continue;
        }
        match operations(&words) {
            Ok(operations) => cheats.push(Cheat { is_always: always.contains(&name), name, operations }),
            Err(error) => wrong.push(format!("{name}: {error}")),
        }
    }
    (cheats, wrong)
}

fn operations(words: &[&str]) -> Result<Vec<Operation>, String> {
    let number = |w: &&str| u32::from_str_radix(w, 16).ok().filter(|_| w.len() == 8).ok_or(format!("{w} is not a word of a cheat"));
    let mut words = words.iter().map(number).collect::<Result<Vec<_>, _>>()?.into_iter();
    let (mut all, mut open) = (Vec::new(), Vec::new());
    while let Some(first) = words.next() {
        let one = operation(first, &mut words).ok_or(format!("{first:08x} is not known, or the end is missing"))?;
        // What begins has to end, or it would be unclear what belongs to it.
        match one {
            Operation::If(..) => open.push(true),
            Operation::Loop(..) => open.push(false),
            Operation::Else if open.last() != Some(&true) => return Err("it has an else without a condition".into()),
            Operation::End if open.pop() != Some(true) => return Err("it has an end without a condition".into()),
            Operation::Again if open.pop() != Some(false) => return Err("it has the end of a loop without a start".into()),
            _ => {}
        }
        all.push(one);
    }
    // A last condition without an end counts until the end of the cheat.
    if open.contains(&false) {
        return Err("a loop has no end".into());
    }
    Ok(all)
}

/// The operation that starts with this word. `None` if it is not known.
fn operation(first: u32, words: &mut impl Iterator<Item = u32>) -> Option<Operation> {
    // The digits, from the left.
    let digit = |i: u32| first >> (28 - 4 * i) & 0xf;
    let register = |i: u32| digit(i) as u8;
    let width = |i: u32| Some(digit(i) as u8).filter(|w| matches!(w, 1 | 2 | 4 | 8));
    let region = |i: u32| Region::numbered(digit(i));
    let mut far = |high: u32| Some((high as u64) << 32 | words.next()? as u64);
    let long = |digits: u32| first & ((1 << (4 * digits)) - 1);
    Some(match digit(0) {
        0 => {
            let (width, region, by) = (width(1)?, region(2)?, register(3));
            let to = To { region: Some(region), register: Some(by), fixed: far(long(2))? };
            Operation::Store { width, to, value: value(width, words)?, then: 0 }
        }
        1 => {
            let (width, region) = (width(1)?, region(2)?);
            let at = To { region: Some(region), register: None, fixed: far(long(2))? };
            Operation::If(Condition::Memory { width, at, compare: digit(3) as u8, value: value(width, words)? })
        }
        2 if digit(1) == 0 => Operation::End,
        2 if digit(1) == 1 => Operation::Else,
        3 if digit(1) == 0 => Operation::Loop(register(3), words.next()?),
        3 if digit(1) == 1 => Operation::Again,
        4 => {
            let high = words.next()?;
            Operation::Set(register(3), (high as u64) << 32 | words.next()? as u64)
        }
        5 => {
            let (width, into, how) = (width(1)?, register(3), digit(4));
            let fixed = far(long(2))?;
            let from = match how {
                0 => To { region: Some(region(2)?), register: None, fixed },
                1 => To { region: None, register: Some(into), fixed },
                _ => return None,
            };
            Operation::Load { width, into, from }
        }
        6 => {
            let (width, at, grows, adds) = (width(1)?, register(3), digit(4) != 0, digit(5) != 0);
            let high = words.next()?;
            let value = Value::Fixed((high as u64) << 32 | words.next()? as u64);
            if adds {
                let to = To { region: None, register: Some(at), fixed: 0 };
                let then = if grows { width } else { 0 };
                return Some(Operation::StoreBy { width, to, by: register(6), value, then });
            }
            let to = To { region: None, register: Some(at), fixed: 0 };
            Operation::Store { width, to, value, then: if grows { width } else { 0 } }
        }
        7 => {
            let (width, register, math) = (width(1)?, register(3), Math::numbered(digit(4)).filter(|_| digit(4) < 5)?);
            Operation::Math { width, into: register, math, left: register, right: Value::Fixed(words.next()? as u64) }
        }
        8 => Operation::If(Condition::Buttons(first & 0x0fff_ffff)),
        9 => {
            let (width, math) = (width(1)?, Math::numbered(digit(2))?);
            let right = if digit(5) == 0 { Value::Register(register(6)) } else { value(width, words)? };
            Operation::Math { width, into: register(3), math, left: register(4), right }
        }
        0xa => {
            let (width, value, at, grows) = (width(1)?, Value::Register(register(2)), register(3), digit(4) != 0);
            let then = if grows { width } else { 0 };
            let own = Some(at);
            match digit(5) {
                0 => Operation::Store { width, to: To { region: None, register: own, fixed: 0 }, value, then },
                1 => Operation::StoreBy { width, to: To { region: None, register: own, fixed: 0 }, by: register(6), value, then },
                2 => Operation::Store { width, to: To { region: None, register: own, fixed: far(long(1))? }, value, then },
                3 => Operation::Store { width, to: To { region: Some(region(6)?), register: own, fixed: 0 }, value, then },
                4 => Operation::Store { width, to: To { region: Some(region(6)?), register: None, fixed: far(long(1))? }, value, then },
                5 => Operation::Store { width, to: To { region: Some(region(6)?), register: own, fixed: far(long(1))? }, value, then },
                _ => return None,
            }
        }
        0xc => match digit(1) {
            0 => {
                let (width, compare, left) = (width(2)?, digit(3) as u8, register(4));
                let to = |region, register, fixed| To { region, register, fixed };
                let right = match digit(5) {
                    0 => Value::Memory(to(Some(region(6)?), None, far(long(1))?)),
                    1 => Value::Memory(to(Some(region(6)?), Some(register(7)), 0)),
                    2 => Value::Memory(to(None, Some(register(6)), far(long(1))?)),
                    3 => return Some(Operation::If(Condition::Sum { width, compare, left, at: [register(6), register(7)] })),
                    4 => value(width, words)?,
                    5 => Value::Register(register(6)),
                    _ => return None,
                };
                Operation::If(Condition::Register { width, compare, left, right })
            }
            1 => Operation::Keep { how: Some(digit(6)).filter(|&h| h < 4)? as u8, into: register(3), from: register(5) },
            2 => Operation::KeepAll { how: Some(digit(2)).filter(|&h| h < 4)? as u8, which: first as u16 },
            3 => {
                let place = (first >> 4 & 0xff) as u8;
                Operation::Shared { place: place & 0x7f, writes: place >= 0x80, register: register(7) }
            }
            _ => return None,
        },
        _ => return None,
    })
}

/// Eight bytes need two words, and everything else one.
fn value(width: u8, words: &mut impl Iterator<Item = u32>) -> Option<Value> {
    let first = words.next()? as u64;
    Some(Value::Fixed(if width == 8 { first << 32 | words.next()? as u64 } else { first }))
}

#[test]
fn names_and_code_are_read() {
    let text = "
        Made by somebody
        {Always}
        04000000 00001234 0000000a
        [ Much money ]
        04000000 02345678 05f5e0ff
        08110000 00000010 00000001 00000002
        [Heading]
        [Bad]
        d0000000
        [Short]
        04000000 00000000
        [Open]
        20000000
    ";
    let (cheats, wrong) = read(text);
    let names: Vec<_> = cheats.iter().map(|c| (c.name.as_str(), c.is_always, c.operations.len())).collect();
    assert_eq!(names, [("Always", true, 1), ("Much money", false, 2)]);
    assert_eq!(wrong.len(), 3, "{wrong:?}");
    let Operation::Store { width: 8, to, value: Value::Fixed(value), then: 0 } = &cheats[1].operations[1] else { panic!() };
    assert_eq!((to.region, to.register, to.fixed, *value), (Some(Region::Heap), Some(1), 0x10, 0x1_0000_0002));
}
