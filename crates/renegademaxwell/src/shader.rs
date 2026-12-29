// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader.rs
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

//! Translates Maxwell shaders to WGSL. The encodings follow NVIDIA's open documentation and the Mesa project.
//!
//! Registers hold raw bits, as the GPU's do. Programs with branches become a list of blocks that run by their number.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Before the instructions.
pub const HEADER_SIZE: usize = 0x50;
/// The register that is always zero, and the predicate that is always true.
const ZERO: u8 = 255;
const TRUE: u8 = 7;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Stage {
    Vertex,
    Fragment,
}

/// What a shader needs from outside.
#[derive(Clone, Default, Debug)]
pub struct Shader {
    body: String,
    registers: BTreeSet<u8>,
    predicates: BTreeSet<u8>,
    /// Whether something looks at the flags of operations.
    flags: bool,
    /// Attributes by their byte offset.
    reads: BTreeSet<u32>,
    writes: BTreeSet<u32>,
    /// Inputs that are the same for a whole triangle.
    flat: BTreeSet<u32>,
    /// Inputs that change evenly on the screen, whatever the perspective.
    linear: BTreeSet<u32>,
    /// Constant buffers, with how many bytes of them are used.
    pub constants: BTreeMap<u32, u32>,
    /// Where texture handles are in the buffer for them, counted in words.
    pub textures: BTreeSet<u32>,
    /// Which components of each color it writes, 4 bits each.
    colors: u32,
    writes_depth: bool,
    /// Bytes that belong to it, with the header.
    pub size: usize,
}

/// Generic attributes start here, with 16 bytes each.
const GENERIC: u32 = 0x80;
const GENERIC_END: u32 = 0x280;
/// The colors and texture coordinates of old OpenGL, which are numbered after the generic ones here.
const COLORS: u32 = 0x280;
const COLORS_END: u32 = 0x2c0;
const COORDINATES: u32 = 0x300;
const COORDINATES_END: u32 = 0x3a0;
const POSITION: u32 = 0x70;
const INSTANCE_NUMBER: u32 = 0x2f8;
const VERTEX_NUMBER: u32 = 0x2fc;
/// The masks that keep an exchange between pixels inside a block of 2 by 2.
const QUAD: u32 = 0x1c03;
const FRONT_FACING: u32 = 0x3fc;

struct Translator<'a> {
    stage: Stage,
    header: [u32; 20],
    out: &'a mut Shader,
}

fn bits(w: u64, at: u32, count: u32) -> u32 {
    (w >> at) as u32 & ((1u64 << count) - 1) as u32
}

fn bit(w: u64, at: u32) -> bool {
    w >> at & 1 != 0
}

/// Translates a program. `code` starts with the header and may go on after the end.
pub fn translate(stage: Stage, code: &[u8]) -> Result<Shader, String> {
    let words: Vec<u64> = code.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
    let first = HEADER_SIZE / 8;
    if words.len() <= first {
        return Err("it is too short".into());
    }
    let header = std::array::from_fn(|i| (words[i / 2] >> (i % 2 * 32)) as u32);
    let mut shader = Shader::default();
    let mut t = Translator { stage, header, out: &mut shader };
    if stage == Stage::Fragment {
        t.out.colors = header[18];
        t.out.writes_depth = header[19] & 2 != 0;
        t.color_registers();
    }
    let flow = Flow::find(&words)?;
    let several = flow.blocks.len() > 1;
    if several {
        t.emit(format_args!("var pc = {first}u;"));
    }
    if flow.goes_back {
        t.emit(format_args!("loop {{"));
    }
    for (&start, block) in &flow.blocks {
        if several {
            t.emit(format_args!("if (pc == {start}u) {{"));
        }
        for at in (start..block.end).filter(|&at| is_code(at)) {
            let w = words[at];
            t.instruction(w).ok_or_else(|| format!("instruction {w:016x} at {:#x} is not known", at * 8))?;
        }
        if several {
            let condition = t.condition(block.condition);
            match (block.taken, block.next) {
                (Some(a), Some(b)) => t.emit(format_args!("pc = select({b}u, {a}u, {condition});")),
                (Some(to), None) | (None, Some(to)) => t.emit(format_args!("pc = {to}u;")),
                (None, None) => {}
            }
            t.emit(format_args!("}}"));
        }
    }
    if flow.goes_back {
        t.emit(format_args!("}}"));
    }
    if several {
        // Never gets here, but the host cannot tell.
        t.emit(format_args!("{EXIT}"));
    }
    shader.size = flow.blocks.values().map(|b| b.end * 8).max().unwrap_or(0);
    Ok(shader)
}

/// Every fourth word tells the hardware how to schedule the next three.
fn is_code(at: usize) -> bool {
    (at - HEADER_SIZE / 8) % 4 != 0
}

/// A run of instructions that are always executed together. Places are counted in words.
struct Block {
    end: usize,
    /// Where it goes if its condition holds, and otherwise.
    taken: Option<usize>,
    next: Option<usize>,
    condition: u32,
}

/// The condition of what moves around: the number of a predicate, 8 if it has to be false, and above that a test of the
/// flags.
fn condition(w: u64) -> u32 {
    bits(w, 16, 4) | bits(w, 0, 4) << 4
}

const ALWAYS: u32 = 0xf7;

/// How a program moves around.
struct Flow {
    blocks: BTreeMap<usize, Block>,
    goes_back: bool,
}

/// What an instruction does to the flow.
enum Step {
    Go,
    /// Remembers a place, by the kind of instruction that goes there.
    Push(Return, usize),
    Pop(Return),
    Jump(usize),
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Return {
    Sync,
    Break,
    Continue,
}

impl Step {
    fn new(w: u64, at: usize) -> Step {
        let target = || {
            let offset = (bits(w, 20, 24) << 8) as i32 >> 8;
            (at as i64 + 1 + offset as i64 / 8) as usize
        };
        match (w >> 48) as u32 & 0xfff0 {
            0xe290 => Step::Push(Return::Sync, target()),
            0xe2a0 => Step::Push(Return::Break, target()),
            0xe2b0 => Step::Push(Return::Continue, target()),
            0xf0f0 if w >> 51 & 1 != 0 => Step::Pop(Return::Sync),
            0xe340 => Step::Pop(Return::Break),
            0xe350 => Step::Pop(Return::Continue),
            0xe240 => Step::Jump(target()),
            0xe300 => Step::Exit,
            _ => Step::Go,
        }
    }
}

impl Flow {
    fn find(words: &[u64]) -> Result<Flow, String> {
        let first = HEADER_SIZE / 8;
        // Follows every path once, with the places that are remembered on the way.
        let mut blocks: BTreeMap<usize, Block> = BTreeMap::new();
        let mut open = vec![(first, Vec::new())];
        let mut entries = BTreeSet::from([first]);
        let mut goes_back = false;
        while let Some((start, mut places)) = open.pop() {
            if blocks.contains_key(&start) {
                continue;
            }
            let mut at = start;
            let block = loop {
                if at >= words.len() {
                    return Err("it does not end".into());
                }
                let w = words[at];
                if !is_code(at) {
                    at += 1;
                    continue;
                }
                let condition = condition(w);
                let (always, never) = (condition == ALWAYS, condition & 15 == 15 || condition >> 4 == 0);
                let to = match Step::new(w, at) {
                    Step::Push(kind, target) => {
                        places.push((kind, target));
                        at += 1;
                        continue;
                    }
                    _ if never => None,
                    Step::Exit if always => break Block { end: at + 1, taken: None, next: None, condition },
                    Step::Jump(target) => Some((target, places.clone())),
                    Step::Pop(kind) => {
                        let index = places.iter().rposition(|p| p.0 == kind).ok_or("it returns to nowhere")?;
                        Some((places[index].1, places[..index].to_vec()))
                    }
                    _ => None,
                };
                at += 1;
                if let Some((target, there)) = to {
                    let target = if target < words.len() && target >= first && !is_code(target) { target + 1 } else { target };
                    if target < first || target >= words.len() {
                        return Err("it jumps outside".into());
                    }
                    goes_back |= target < at;
                    entries.insert(target);
                    open.push((target, there));
                    if !always {
                        let next = if is_code(at) { at } else { at + 1 };
                        entries.insert(next);
                        open.push((next, places.clone()));
                        break Block { end: at, taken: Some(target), next: Some(next), condition };
                    }
                    break Block { end: at, taken: Some(target), next: None, condition };
                }
            };
            blocks.insert(start, block);
        }
        // Some blocks run into the middle of others. Cut them there.
        let mut cut = BTreeMap::new();
        for (start, block) in blocks {
            match entries.range(start + 1..block.end).next() {
                Some(&entry) => cut.insert(start, Block { end: entry, taken: None, next: Some(entry), condition: ALWAYS }),
                None => cut.insert(start, block),
            };
        }
        Ok(Flow { blocks: cut, goes_back })
    }
}

impl Translator<'_> {
    fn emit(&mut self, line: std::fmt::Arguments) {
        self.out.body.write_fmt(line).unwrap();
        self.out.body.push('\n');
    }

    fn reg(&mut self, r: u32) -> String {
        let r = r as u8;
        if r == ZERO {
            return "0u".into();
        }
        self.out.registers.insert(r);
        format!("r{r}")
    }

    fn float(&mut self, r: u32) -> String {
        if r as u8 == ZERO { "0.0".into() } else { format!("bitcast<f32>({})", self.reg(r)) }
    }

    fn set(&mut self, r: u32, value: &str) {
        if r as u8 != ZERO {
            let r = self.reg(r);
            self.emit(format_args!("{r} = {value};"));
        }
    }

    fn set_float(&mut self, r: u32, value: &str, saturate: bool) {
        let value = if saturate { format!("clamp({value}, 0.0, 1.0)") } else { value.to_string() };
        self.set(r, &format!("bitcast<u32>({value})"));
    }

    fn predicate(&mut self, p: u32, not: bool) -> String {
        if p as u8 == TRUE {
            return (!not).to_string();
        }
        self.out.predicates.insert(p as u8);
        if not { format!("!p{p}") } else { format!("p{p}") }
    }

    /// A test of the flags that the last operation left, which are only kept if something asks for them.
    fn flags(&mut self, test: u32) -> String {
        self.out.flags = true;
        // Both flags together mean that something was not a number.
        match test {
            0 => "false",
            1 => "(negative && !none)",
            2 => "(none && !negative)",
            3 => "(negative != none)",
            4 => "!(negative || none)",
            5 => "!none",
            6 => "!negative",
            7 => "!(negative && none)",
            8 => "(negative && none)",
            9 => "negative",
            10 => "none",
            11 => "(negative || none)",
            12 => "(negative == none)",
            13 => "(negative || !none)",
            14 => "(!negative || none)",
            _ => "true",
        }
        .into()
    }

    fn condition(&mut self, condition: u32) -> String {
        let predicate = self.predicate(condition & 7, condition & 8 != 0);
        if condition >> 4 == 15 { predicate } else { format!("({predicate} && {})", self.flags(condition >> 4)) }
    }

    /// Runs something if the flags are right.
    fn when(&mut self, w: u64, what: &str) {
        if bits(w, 0, 4) == 15 {
            self.emit(format_args!("{what}"));
        } else {
            let test = self.flags(bits(w, 0, 4));
            self.emit(format_args!("if ({test}) {{ {what} }}"));
        }
    }

    /// Two operands and an addend, one of the last two being a constant or an immediate.
    fn three(&mut self, w: u64) -> (String, String) {
        if w >> 56 == 0x53 {
            let z = self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4);
            (self.reg(bits(w, 39, 8)), z)
        } else {
            (self.second(w), self.reg(bits(w, 39, 8)))
        }
    }

    /// The result of a comparison in a register, as a float or with all bits the same.
    fn set_compared(&mut self, w: u64, compared: &str, float: bool) {
        let with = self.predicate(bits(w, 39, 3), bit(w, 42));
        let yes = if float { "0x3f800000u" } else { "0xffffffffu" };
        self.emit(format_args!("{{ let c = {compared} {} {with};", joint(bits(w, 45, 2))));
        self.set(bits(w, 0, 8), &format!("select(0u, {yes}, c)"));
        if bit(w, 47) {
            self.out.flags = true;
            self.emit(format_args!("none = !c; negative = {};", if float { "false" } else { "c" }));
        }
        self.emit(format_args!("}}"));
    }

    /// A comparison of whole numbers.
    fn compare_integers(&mut self, w: u64, x: String, y: String) -> Option<String> {
        let of = |x: String| if bit(w, 48) { format!("bitcast<i32>({x})") } else { x };
        let sign = match bits(w, 49, 3) {
            0 => return Some("false".into()),
            1 => "<",
            2 => "==",
            3 => "<=",
            4 => ">",
            5 => "!=",
            6 => ">=",
            _ => return Some("true".into()),
        };
        Some(format!("({} {sign} {})", of(x), of(y)))
    }

    fn constant(&mut self, buffer: u32, offset: u32) -> String {
        let size = self.out.constants.entry(buffer).or_default();
        *size = (*size).max(offset + 4);
        format!("{}{buffer}[{}][{}]", self.prefix('c'), offset / 16, offset / 4 % 4)
    }

    fn prefix(&self, kind: char) -> String {
        format!("{}{kind}", if self.stage == Stage::Vertex { 'v' } else { 'f' })
    }

    /// The second operand, which has three forms: a register, a constant or an immediate.
    fn second(&mut self, w: u64) -> String {
        match w >> 60 {
            5 => self.reg(bits(w, 20, 8)),
            4 => self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4),
            // As the top of a float.
            _ => format!("{:#x}u", bits(w, 20, 19) << 12 | bits(w, 56, 1) << 31),
        }
    }

    fn second_float(&mut self, w: u64) -> String {
        let bits = self.second(w);
        // Naga does not take constants that are not finite, and a variable never is one.
        if w >> 60 == 3 { format!("bitcast<f32>(zero | {bits})") } else { format!("bitcast<f32>({bits})") }
    }

    fn instruction(&mut self, w: u64) -> Option<()> {
        let (guard, not) = (bits(w, 16, 3), bit(w, 19));
        let always = guard as u8 == TRUE && !not;
        if guard as u8 == TRUE && not {
            // Never runs.
            return Some(());
        }
        if !always {
            let condition = self.predicate(guard, not);
            self.emit(format_args!("if ({condition}) {{"));
        }
        self.operation(w)?;
        if !always {
            self.emit(format_args!("}}"));
        }
        Some(())
    }

    fn operation(&mut self, w: u64) -> Option<()> {
        let (dst, a) = (bits(w, 0, 8), bits(w, 8, 8));
        let sat = bit(w, 50);
        let top = (w >> 48) as u32;
        // Operations whose second operand has all three forms, by the register form.
        let common = match top >> 12 {
            5 if top & 0xff00 == 0x5c00 => Some(top & 0xf8),
            4 if top & 0xff00 == 0x4c00 => Some(top & 0xf8),
            3 if top & 0xfe00 == 0x3800 => Some(top & 0xf8),
            _ => None,
        };
        match common {
            Some(0x58) => {
                let (x, y) = (self.float(a), self.second_float(w));
                let (x, y) = (modified(x, bit(w, 46), bit(w, 48)), modified(y, bit(w, 49), bit(w, 45)));
                self.set_float(dst, &format!("({x} + {y})"), sat);
                return Some(());
            }
            Some(0x60) => {
                let (x, y) = (self.float(a), self.second_float(w));
                let (x, y) = (modified(x, bit(w, 46), bit(w, 48)), modified(y, bit(w, 49), bit(w, 45)));
                let least = self.predicate(bits(w, 39, 3), bit(w, 42));
                self.set_float(dst, &format!("select(max({x}, {y}), min({x}, {y}), {least})"), false);
                return Some(());
            }
            Some(0x68) if bits(w, 41, 3) != 7 => {
                const SCALES: [&str; 7] = ["1.0", "0.5", "0.25", "0.125", "8.0", "4.0", "2.0"];
                let (x, y) = (self.float(a), self.second_float(w));
                let y = modified(y, false, bit(w, 48));
                let scale = SCALES[bits(w, 41, 3) as usize];
                let y = if scale == SCALES[0] { y } else { format!("{y} * {scale}") };
                self.set_float(dst, &format!("({x} * {y})"), sat);
                return Some(());
            }
            // Range reduction for sines and powers, which the host does itself.
            Some(0x90) => {
                let y = self.second_float(w);
                self.set_float(dst, &modified(y, bit(w, 49), bit(w, 45)), false);
                return Some(());
            }
            // Whole numbers. Carries between instructions are not known here.
            Some(kind @ (0x00 | 0x10 | 0x18 | 0x20 | 0x28 | 0x40 | 0x48)) if bits(w, 43, 1) == 0 && !bit(w, 47) => {
                return self.integer_operation(w, kind);
            }
            // From whole numbers to floats, and back.
            Some(0xb8) if bits(w, 8, 2) == 2 && bits(w, 10, 2) < 3 => {
                let y = self.second_integer(w);
                let (size, signed) = (8 << bits(w, 10, 2), bit(w, 13));
                let from = bits(w, 41, 2) * 8;
                let y = if signed { format!("bitcast<i32>({y})") } else { y };
                let y = if size < 32 { format!("extractBits({y}, {from}u, {size}u)") } else { y };
                let y = modified(format!("f32({y})"), bit(w, 49), bit(w, 45));
                self.set_float(dst, &y, false);
                return Some(());
            }
            Some(0xb0) if bits(w, 8, 2) == 2 && bits(w, 10, 2) == 2 => {
                let y = self.second_float(w);
                let y = modified(y, bit(w, 49), bit(w, 45));
                let function = ["round", "floor", "ceil", "trunc"][bits(w, 39, 2) as usize];
                // Too large numbers become the largest one, and what is not a number becomes zero.
                let (kind, least, most, end) = if bit(w, 12) {
                    ("i32", "-2147483648.0", "2147483648.0", "0x7fffffffu")
                } else {
                    ("u32", "0.0", "4294967296.0", "0xffffffffu")
                };
                self.emit(format_args!("{{ let y = {function}({y});"));
                let inside = format!("u32({kind}(select(max(y, {least}), 0.0, y >= {most} || y != y)))");
                self.set(dst, &format!("select({inside}, {end}, y >= {most})"));
                self.emit(format_args!("}}"));
                return Some(());
            }
            Some(0x98) => {
                // Immediates of moves are whole numbers.
                let value = if w >> 60 == 3 { format!("{:#x}u", integer(w)) } else { self.second(w) };
                self.set(dst, &value);
                return Some(());
            }
            Some(0xa0) => {
                let (x, y) = (self.reg(a), self.second(w));
                let p = self.predicate(bits(w, 39, 3), bit(w, 42));
                self.set(dst, &format!("select({y}, {x}, {p})"));
                return Some(());
            }
            // Between floats of 32 bits, maybe rounding to whole numbers.
            Some(0xa8) if bits(w, 8, 2) == 2 && bits(w, 10, 2) == 2 => {
                let y = self.second_float(w);
                let y = modified(y, bit(w, 49), bit(w, 45));
                let function = match bits(w, 39, 4) {
                    0 | 3 => "",
                    8 => "round",
                    9 => "floor",
                    10 => "ceil",
                    11 => "trunc",
                    _ => return None,
                };
                self.set_float(dst, &format!("{function}({y})"), sat);
                return Some(());
            }
            _ => {}
        }
        match top {
            // A move of 32 bits.
            0x0100..=0x010f => self.set(dst, &format!("{:#x}u", bits(w, 20, 32))),
            // Multiply and add, with a constant or immediate as one of the factors or a constant as the addend.
            0x5980..=0x59ff | 0x5180..=0x51ff | 0x4980..=0x49ff | 0x3280..=0x32ff | 0x3380..=0x33ff => {
                let x = self.float(a);
                let (y, z) = if top & 0xff80 == 0x5180 {
                    let z = self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4);
                    (self.float(bits(w, 39, 8)), format!("bitcast<f32>({z})"))
                } else {
                    (self.second_float(w), self.float(bits(w, 39, 8)))
                };
                let (y, z) = (modified(y, false, bit(w, 48)), modified(z, false, bit(w, 49)));
                // Naga has no real fused operation on every host, and nothing here depends on it.
                self.set_float(dst, &format!("({x} * {y} + {z})"), sat);
            }
            // Additions, products and logic with an immediate of 32 bits.
            0x0800..=0x0bff if !bit(w, 52) => {
                let x = self.float(a);
                let x = modified(x, bit(w, 54), bit(w, 56));
                let y = format!("bitcast<f32>(zero | {:#x}u)", bits(w, 20, 32));
                let y = modified(y, bit(w, 57), bit(w, 53));
                self.set_float(dst, &format!("({x} + {y})"), false);
            }
            0x1e00..=0x1eff | 0x1f00..=0x1fff if !bit(w, 52) => {
                let x = self.float(a);
                self.set_float(dst, &format!("({x} * bitcast<f32>(zero | {:#x}u))", bits(w, 20, 32)), bit(w, 55));
            }
            0x1c00..=0x1dff if bits(w, 52, 3) == 0 => {
                let x = self.reg(a);
                self.set(dst, &format!("({} + {:#x}u)", opposite(x, bit(w, 56)), bits(w, 20, 32)));
            }
            0x0400..=0x07ff if !bit(w, 52) && !bit(w, 57) => {
                let (x, y) = (self.reg(a), format!("{:#x}u", bits(w, 20, 32)));
                self.set(dst, &logic(bits(w, 53, 2), &inverted(x, bit(w, 55)), &inverted(y, bit(w, 56))));
            }
            // Multiply and add with factors of 16 bits, of which programs build larger products.
            0x5b00..=0x5b3f | 0x5100..=0x517f | 0x4e00..=0x4fff | 0x3600..=0x363f | 0x3700..=0x373f
                if !bit(w, 38) && !bit(w, 47) =>
            {
                self.short_product(w)?;
            }
            // The value that a neighbor in a block of 2 by 2 pixels has, and a sum whose signs depend on the place in it.
            // Together they are how programs find how fast something changes.
            0xef10..=0xef17 if self.stage == Stage::Fragment && bits(w, 28, 4) == 0b1111 && bits(w, 34, 13) == QUAD => {
                let (function, side) = match bits(w, 20, 5) {
                    1 => ("dpdxFine", 0),
                    2 => ("dpdyFine", 1),
                    _ => return None,
                };
                let x = self.float(a);
                self.set_float(dst, &format!("({x} + {function}({x}) * towards(position[{side}]))"), false);
            }
            0x50f8..=0x50ff if self.stage == Stage::Fragment => {
                let (x, y) = (self.float(a), self.float(bits(w, 20, 8)));
                self.set_float(dst, &format!("signed_sum({x}, {y}, {:#x}u, position)", bits(w, 28, 8)), false);
            }
            // Reading a constant whose place is computed.
            0xef90..=0xef97 if bits(w, 44, 2) == 0 && matches!(bits(w, 48, 3), 4 | 5) => {
                let from = (bits(w, 20, 16) << 16) as i32 >> 16;
                let buffer = bits(w, 36, 5);
                // All of it may be read.
                self.out.constants.insert(buffer, 0x1_0000);
                let (x, c) = (self.reg(a), self.prefix('c'));
                let count = if bits(w, 48, 3) == 5 { 2 } else { 1 };
                self.emit(format_args!("{{ let at = ({x} + {:#x}u) / 4u;", from as u32));
                for i in 0..count {
                    let place = format!("(at + {i}u)");
                    self.set(dst + i, &format!("{c}{buffer}[{place} / 4u % 4096u][{place} % 4u]"));
                }
                self.emit(format_args!("}}"));
            }
            0x5080..=0x5087 => {
                let x = self.float(a);
                let x = modified(x, bit(w, 46), bit(w, 48));
                let value = match bits(w, 20, 4) {
                    0 => format!("cos({x})"),
                    1 => format!("sin({x})"),
                    2 => format!("exp2({x})"),
                    3 => format!("log2({x})"),
                    4 => format!("(1.0 / {x})"),
                    5 => format!("inverseSqrt({x})"),
                    8 => format!("sqrt({x})"),
                    _ => return None,
                };
                self.set_float(dst, &value, sat);
            }
            // Comparing floats into predicates.
            0x5bb0..=0x5bbf | 0x4bb0..=0x4bbf | 0x36b0..=0x36bf | 0x37b0..=0x37bf => {
                let (x, y) = (self.float(a), self.second_float(w));
                let (x, y) = (modified(x, bit(w, 7), bit(w, 43)), modified(y, bit(w, 44), bit(w, 6)));
                let compared = compare(bits(w, 48, 4), &x, &y);
                self.set_predicates(w, &compared);
            }
            // The same for whole numbers.
            0x5b60..=0x5b6f | 0x4b60..=0x4b6f | 0x3660..=0x366f | 0x3760..=0x376f if !bit(w, 43) => {
                let (x, y) = (self.reg(a), self.second_integer(w));
                let compared = self.compare_integers(w, x, y)?;
                self.set_predicates(w, &compared);
            }
            // The flags and other predicates.
            0x50a0..=0x50a7 => {
                let compared = self.flags(bits(w, 8, 4));
                self.set_predicates(w, &compared);
            }
            0x5090..=0x5097 => {
                let (x, y) = (self.predicate(bits(w, 12, 3), bit(w, 15)), self.predicate(bits(w, 29, 3), bit(w, 32)));
                self.set_predicates(w, &format!("({x} {} {y})", joint(bits(w, 24, 2))));
            }
            // The same into registers.
            0x5800..=0x58ff | 0x4800..=0x48ff | 0x3000..=0x31ff => {
                let (x, y) = (self.float(a), self.second_float(w));
                let (x, y) = (modified(x, bit(w, 54), bit(w, 43)), modified(y, bit(w, 44), bit(w, 53)));
                let compared = compare(bits(w, 48, 4), &x, &y);
                self.set_compared(w, &compared, bit(w, 52));
            }
            0x5b50..=0x5b5f | 0x4b50..=0x4b5f | 0x3650..=0x365f | 0x3750..=0x375f if !bit(w, 43) => {
                let (x, y) = (self.reg(a), self.second_integer(w));
                let compared = self.compare_integers(w, x, y)?;
                self.set_compared(w, &compared, bit(w, 44));
            }
            // One of two values, by comparing a third one with zero.
            0x5b40..=0x5b4f | 0x4b40..=0x4b4f | 0x5340..=0x534f | 0x3640..=0x364f | 0x3740..=0x374f => {
                let (x, (mut y, z)) = (self.reg(a), self.three(w));
                if w >> 60 == 3 {
                    y = format!("{:#x}u", integer(w));
                }
                let compared = self.compare_integers(w, z, "0u".into())?;
                self.set(dst, &format!("select({y}, {x}, {compared})"));
            }
            0x5ba0..=0x5baf | 0x4ba0..=0x4baf | 0x53a0..=0x53af | 0x36a0..=0x36af | 0x37a0..=0x37af => {
                let (x, (y, z)) = (self.reg(a), self.three(w));
                let z = modified(format!("bitcast<f32>({z})"), false, bit(w, 43));
                let compared = compare(bits(w, 48, 4), &z, "0.0");
                self.set(dst, &format!("select({y}, {x}, {compared})"));
            }
            // Loading and storing attributes.
            0xefd8..=0xefdf if a as u8 == ZERO => {
                for i in 0..=bits(w, 47, 2) {
                    let value = self.read(bits(w, 20, 10) + i * 4)?;
                    self.set(dst + i, &value);
                }
            }
            0xeff0..=0xeff7 if a as u8 == ZERO && self.stage == Stage::Vertex => {
                for i in 0..=bits(w, 47, 2) {
                    let at = bits(w, 20, 10) + i * 4;
                    let source = if dst as u8 == ZERO { "0u".into() } else { self.reg(dst + i) };
                    self.out.writes.insert(at);
                    self.emit(format_args!("o{at} = {source};"));
                }
            }
            0xe000..=0xe0ff if a as u8 == ZERO && self.stage == Stage::Fragment => {
                self.interpolate(w)?;
            }
            _ if top & 0xf838 == 0xc038 => self.long_sample(w)?,
            0xd000..=0xd1ff | 0xd800..=0xd9ff => self.short_sample(w)?,
            0xe330..=0xe33f => self.when(w, "discard;"),
            0xe300..=0xe30f => self.when(w, EXIT),
            // Nothing to do, or done by the flow between blocks.
            0x50b0..=0x50bf | 0xe240..=0xe24f | 0xe290..=0xe2bf | 0xe340..=0xe35f | 0xf0f0..=0xf0ff => {}
            _ => return None,
        }
        Some(())
    }

    /// Hands the result of a comparison, joined with another predicate, to one predicate and its opposite to another.
    fn set_predicates(&mut self, w: u64, compared: &str) {
        let with = self.predicate(bits(w, 39, 3), bit(w, 42));
        let join = joint(bits(w, 45, 2));
        self.emit(format_args!("{{ let c = {compared}; let q = {with};"));
        for (p, value) in [(bits(w, 3, 3), "c"), (bits(w, 0, 3), "!c")] {
            if p as u8 != TRUE {
                let p = self.predicate(p, false);
                self.emit(format_args!("{p} = ({value} {join} q);"));
            }
        }
        self.emit(format_args!("}}"));
    }

    /// The second operand as a whole number.
    fn second_integer(&mut self, w: u64) -> String {
        if w >> 60 == 3 { format!("{:#x}u", integer(w)) } else { self.second(w) }
    }

    fn integer_operation(&mut self, w: u64, kind: u32) -> Option<()> {
        let (x, y) = (self.reg(bits(w, 8, 8)), self.second_integer(w));
        let signed = bit(w, 48);
        let value = match kind {
            // Part of a number, with its place in the lowest byte and its size in the next.
            0x00 if !bit(w, 40) => {
                let x = if signed { format!("bitcast<i32>({x})") } else { x };
                format!("u32(extractBits({x}, min({y} & 255u, 31u), min({y} >> 8u & 255u, 32u)))")
            }
            0x10 if !bit(w, 50) => format!("({} + {})", opposite(x, bit(w, 49)), opposite(y, bit(w, 48))),
            0x18 => {
                let x = opposite(x, bit(w, 49));
                format!("(({x} << {}u) + {})", bits(w, 39, 5), opposite(y, bit(w, 48)))
            }
            0x20 => {
                let least = self.predicate(bits(w, 39, 3), bit(w, 42));
                let of = |x: String| if signed { format!("bitcast<i32>({x})") } else { x };
                let (x, y) = (of(x), of(y));
                format!("u32(select(max({x}, {y}), min({x}, {y}), {least}))")
            }
            0x28 if !bit(w, 40) => {
                let by = if bit(w, 39) { format!("({y} & 31u)") } else { format!("min({y}, 31u)") };
                // Shifting by 32 or more leaves nothing, or only the sign.
                match (signed, bit(w, 39)) {
                    (true, _) => format!("u32(bitcast<i32>({x}) >> {by})"),
                    (false, true) => format!("({x} >> {by})"),
                    (false, false) => format!("select({x} >> {by}, 0u, {y} > 31u)"),
                }
            }
            0x40 => {
                let (x, y) = (inverted(x, bit(w, 39)), inverted(y, bit(w, 40)));
                let value = logic(bits(w, 41, 2), &x, &y);
                let tested = match bits(w, 44, 2) {
                    0 => "false".to_string(),
                    1 => "true".to_string(),
                    2 => format!("({value} == 0u)"),
                    _ => format!("({value} != 0u)"),
                };
                let p = bits(w, 48, 3);
                if p as u8 != TRUE {
                    // The register may be one of the operands, so the predicate comes first.
                    let p = self.predicate(p, false);
                    self.emit(format_args!("{p} = {tested};"));
                }
                value
            }
            0x48 if bit(w, 39) => format!("({x} << ({y} & 31u))"),
            0x48 => format!("select({x} << min({y}, 31u), 0u, {y} > 31u)"),
            _ => return None,
        };
        self.set(bits(w, 0, 8), &value);
        Some(())
    }

    fn short_product(&mut self, w: u64) -> Option<()> {
        let x = self.reg(bits(w, 8, 8));
        let constant = |t: &mut Self| t.constant(bits(w, 34, 5), bits(w, 20, 14) * 4);
        // The full factor and addend, which half of the factor, how the addend is used, and two switches.
        let (y, z, high, select, shift, merge) = match w >> 56 {
            0x5b => {
                let (y, z) = (self.reg(bits(w, 20, 8)), self.reg(bits(w, 39, 8)));
                (y, z, bit(w, 35), bits(w, 50, 3), bit(w, 36), bit(w, 37))
            }
            0x51 => {
                let (y, z) = (self.reg(bits(w, 39, 8)), constant(self));
                (y, z, bit(w, 52), bits(w, 50, 2), false, false)
            }
            0x4e | 0x4f => {
                let (y, z) = (constant(self), self.reg(bits(w, 39, 8)));
                (y, z, bit(w, 52), bits(w, 50, 2), bit(w, 55), bit(w, 56))
            }
            _ => {
                let (y, z) = (format!("{:#x}u", bits(w, 20, 16)), self.reg(bits(w, 39, 8)));
                (y, z, false, bits(w, 50, 3), bit(w, 36), bit(w, 37))
            }
        };
        let half = |v: &str, high: bool, signed: bool| {
            let from = if high { 16 } else { 0 };
            if signed {
                format!("u32(extractBits(bitcast<i32>({v}), {from}u, 16u))")
            } else {
                format!("extractBits({v}, {from}u, 16u)")
            }
        };
        let product = format!("{} * {}", half(&x, bit(w, 53), bit(w, 48)), half(&y, high, bit(w, 49)));
        let product = if shift { format!("(({product}) << 16u)") } else { format!("({product})") };
        let z = match select {
            0 => z,
            1 => format!("({z} & 0xffffu)"),
            2 => format!("({z} >> 16u)"),
            4 => format!("(({y} << 16u) + {z})"),
            _ => return None,
        };
        let sum = format!("({product} + {z})");
        let value = if merge { format!("({sum} & 0xffffu | ({y} << 16u))") } else { sum };
        self.set(bits(w, 0, 8), &value);
        Some(())
    }

    /// Texture sampling with all options, of which only the common ones are known here.
    fn long_sample(&mut self, w: u64) -> Option<()> {
        const TWO_DIMENSIONS: u32 = 2;
        let (compares, moves) = (bit(w, 50), bit(w, 54));
        if bits(w, 28, 3) != TWO_DIMENSIONS || compares || moves {
            return None;
        }
        let a = bits(w, 8, 8);
        let (u, v) = (self.float(a), self.float(a + 1));
        let index = bits(w, 36, 13);
        self.out.textures.insert(index);
        let (t, s, z) = (self.prefix('t'), self.prefix('s'), self.prefix('z'));
        let place = format!("{t}{index}, {s}{index}, vec2f({u}, {v})");
        let sample = match (bits(w, 55, 3), self.stage) {
            (0, Stage::Fragment) => format!("textureSample({place})"),
            (0 | 1, _) => format!("textureSampleLevel({place}, 0.0)"),
            (2, Stage::Fragment) => format!("textureSampleBias({place}, {})", self.float(bits(w, 20, 8))),
            (3, _) => format!("textureSampleLevel({place}, {})", self.float(bits(w, 20, 8))),
            _ => return None,
        };
        self.emit(format_args!("{{ let t = bitcast<vec4u>(sources({sample}, u.{z}{index}));"));
        let wanted = (0..4).filter(|c| bit(w, 31 + c));
        for (i, c) in wanted.enumerate() {
            self.set(bits(w, 0, 8) + i as u32, &format!("t[{c}]"));
        }
        self.emit(format_args!("}}"));
        Some(())
    }

    fn read(&mut self, at: u32) -> Option<String> {
        if self.stage == Stage::Vertex {
            match at {
                INSTANCE_NUMBER => return Some("u.ids.y".into()),
                VERTEX_NUMBER => return Some("(u.ids.x + index)".into()),
                _ => {}
            }
        }
        let known = (GENERIC..GENERIC_END).contains(&at) && self.stage == Stage::Vertex;
        known.then(|| {
            self.out.reads.insert(at);
            format!("in{}[{}]", (at - GENERIC) / 16, at / 4 % 4)
        })
    }

    fn interpolate(&mut self, w: u64) -> Option<()> {
        const MULTIPLY: u32 = 1;
        const CONSTANT: u32 = 2;
        let (at, mode) = (bits(w, 28, 10), bits(w, 54, 2));
        let mut value = match at {
            FRONT_FACING => {
                self.set(bits(w, 0, 8), "select(0u, 0xffffffffu, facing)");
                return Some(());
            }
            POSITION..GENERIC => format!("position[{}]", at / 4 % 4),
            GENERIC..COLORS_END | COORDINATES..COORDINATES_END => {
                self.out.reads.insert(at);
                // How the hardware interpolates, 2 bits for each component.
                let (words, first) = match at {
                    COLORS..COLORS_END => (14, COLORS),
                    COORDINATES.. => (15, COORDINATES),
                    _ => (6, GENERIC),
                };
                let index = (at - first) / 4;
                let kind = self.header[words + index as usize / 16] >> (index % 16 * 2) & 3;
                let value = format!("in{}[{}]", (at - GENERIC) / 16, at / 4 % 4);
                if kind == 1 || mode == CONSTANT {
                    self.out.flat.insert((at - GENERIC) / 16);
                    value
                } else if kind == 3 {
                    self.out.linear.insert((at - GENERIC) / 16);
                    value
                } else {
                    // Without the perspective division, which the program does itself.
                    format!("({value} * position.w)")
                }
            }
            _ => return None,
        };
        if mode == MULTIPLY {
            let by = self.float(bits(w, 20, 8));
            value = format!("({value} * {by})");
        }
        self.set_float(bits(w, 0, 8), &value, bit(w, 51));
        Some(())
    }

    /// Texture sampling in its short form.
    fn short_sample(&mut self, w: u64) -> Option<()> {
        let (a, b) = (bits(w, 8, 8), bits(w, 20, 8));
        let index = bits(w, 36, 13);
        let (first, second) = (bits(w, 0, 8), bits(w, 28, 8));
        let pick = bits(w, 50, 3) as usize;
        // Results of 16 bits are not known here.
        if !bit(w, 59) {
            return None;
        }
        let (u, v, level) = match bits(w, 53, 4) {
            1 => (self.float(a), self.float(b), None),
            2 => (self.float(a), self.float(b), Some("0.0".to_string())),
            3 => (self.float(a), self.float(a + 1), Some(self.float(b))),
            _ => return None,
        };
        // Only fragments know how large a texture is on the screen.
        let level = level.or((self.stage == Stage::Vertex).then(|| "0.0".to_string()));
        self.out.textures.insert(index);
        let (t, s, z) = (self.prefix('t'), self.prefix('s'), self.prefix('z'));
        let at = format!("vec2f({u}, {v})");
        let sample = match level {
            Some(level) => format!("textureSampleLevel({t}{index}, {s}{index}, {at}, {level})"),
            None => format!("textureSample({t}{index}, {s}{index}, {at})"),
        };
        let components: &[usize] = if second as u8 == ZERO {
            [&[0][..], &[1], &[2], &[3], &[0, 1], &[0, 3], &[1, 3], &[2, 3]][pick]
        } else {
            [&[0, 1, 2][..], &[0, 1, 3], &[0, 2, 3], &[1, 2, 3], &[0, 1, 2, 3]].get(pick)?
        };
        self.emit(format_args!("{{ let t = bitcast<vec4u>(sources({sample}, u.{z}{index}));"));
        for (i, c) in components.iter().enumerate() {
            let to = if i < 2 { first + i as u32 } else { second + i as u32 - 2 };
            self.set(to, &format!("t[{c}]"));
        }
        self.emit(format_args!("}}"));
        Some(())
    }

    /// Makes sure that the registers that hold the results exist.
    fn color_registers(&mut self) {
        let count = self.out.color_registers().count() as u32 + 2;
        (0..count).for_each(|r| {
            self.reg(r);
        });
    }
}

/// Marks where the results of a stage are handed over.
const EXIT: &str = "@exit@";

/// The immediate as a whole number of 20 bits with a sign.
fn integer(w: u64) -> u32 {
    let v = bits(w, 20, 19) | bits(w, 56, 1) << 19;
    ((v << 12) as i32 >> 12) as u32
}

/// Minus a whole number.
fn opposite(value: String, negative: bool) -> String {
    if negative { format!("(0u - {value})") } else { value }
}

fn inverted(value: String, not: bool) -> String {
    if not { format!("(~{value})") } else { value }
}

/// How a predicate joins another one.
fn joint(operation: u32) -> &'static str {
    ["&&", "||", "!=", "!="][operation as usize]
}

fn logic(operation: u32, x: &str, y: &str) -> String {
    match operation {
        0 => format!("({x} & {y})"),
        1 => format!("({x} | {y})"),
        2 => format!("({x} ^ {y})"),
        _ => y.to_string(),
    }
}

fn modified(value: String, absolute: bool, negative: bool) -> String {
    let value = if absolute { format!("abs({value})") } else { value };
    if negative { format!("(-{value})") } else { value }
}

/// The second half of the comparisons is also true if one side is not a number.
fn compare(op: u32, x: &str, y: &str) -> String {
    match op {
        0 => "false".into(),
        1 => format!("({x} < {y})"),
        2 => format!("({x} == {y})"),
        3 => format!("({x} <= {y})"),
        4 => format!("({x} > {y})"),
        5 => format!("({x} < {y} || {x} > {y})"),
        6 => format!("({x} >= {y})"),
        7 => format!("({x} == {x} && {y} == {y})"),
        8 => format!("({x} != {x} || {y} != {y})"),
        9 => format!("!({x} >= {y})"),
        10 => format!("!({x} < {y} || {x} > {y})"),
        11 => format!("!({x} > {y})"),
        12 => format!("!({x} <= {y})"),
        13 => format!("({x} != {y})"),
        14 => format!("!({x} < {y})"),
        _ => "true".into(),
    }
}

/// What a binding of a program is, in order from binding 1. Binding 0 has the `Setup`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binding {
    Constants { stage: Stage, buffer: u32, size: u32 },
    /// A texture and, in the next binding, its sampler.
    Texture { stage: Stage, handle: u32 },
}

/// A pair of shaders in one WGSL module, with entry points `vertex` and `fragment`.
///
/// Binding 0 has, as vectors of 4: scale and offset from clip space to the host's, and then the component sources
/// of each texture in the order of the bindings.
#[derive(Clone, Debug)]
pub struct Program {
    pub wgsl: String,
    pub bindings: Vec<Binding>,
    /// Vertex attributes that are used. All of them are vectors of 4 words, at the location with their number.
    pub attributes: Vec<u32>,
    /// How many colors come out.
    pub colors: usize,
}

const HELPERS: &str = "
fn sources(t: vec4f, s: vec4u) -> vec4f {
    var all = array<f32, 8>(0.0, 0.0, t.x, t.y, t.z, t.w, 1.0, 1.0);
    return vec4f(all[s.x], all[s.y], all[s.z], all[s.w]);
}
// Where the other pixel of a pair is.
fn towards(at: f32) -> f32 { return select(-1.0, 1.0, (u32(at) & 1u) == 0u); }
fn signed_sum(x: f32, y: f32, signs: u32, at: vec4f) -> f32 {
    let place = (u32(at.x) & 1u) + (u32(at.y) & 1u) * 2u;
    switch signs >> (place * 2u) & 3u {
        case 0u: { return x + y; }
        case 1u: { return x - y; }
        case 2u: { return y - x; }
        default: { return y; }
    }
}
";

impl Shader {
    /// Colors and components that are written, in the order of their registers.
    fn color_registers(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        (0..32).filter(|i| self.colors >> i & 1 != 0).map(|i| (i / 4, i % 4))
    }

    fn locals(&self, out: &mut String) {
        out.push_str("var zero = 0u;\n");
        self.registers.iter().for_each(|r| writeln!(out, "var r{r} = 0u;").unwrap());
        if self.flags {
            writeln!(out, "var none = false; var negative = false;").unwrap();
        }
        self.predicates.iter().for_each(|p| writeln!(out, "var p{p} = false;").unwrap());
    }
}

/// The numbers of the vectors that attributes are in.
fn vectors(offsets: &BTreeSet<u32>) -> BTreeSet<u32> {
    offsets.iter().map(|o| (o - GENERIC) / 16).collect()
}

pub fn link(vertex: &Shader, fragment: &Shader) -> Program {
    let mut w = String::new();
    let mut bindings = Vec::new();
    let mut setup = String::from("struct Setup { scale: vec4f, offset: vec4f, ids: vec4u,\n");
    let mut globals = String::new();
    let mut at = 1;
    for (stage, shader, p) in [(Stage::Vertex, vertex, 'v'), (Stage::Fragment, fragment, 'f')] {
        for (&buffer, &size) in &shader.constants {
            let size = size.next_multiple_of(16);
            let count = size / 16;
            writeln!(globals, "@group(0) @binding({at}) var<uniform> {p}c{buffer}: array<vec4u, {count}>;").unwrap();
            bindings.push(Binding::Constants { stage, buffer, size });
            at += 1;
        }
        for &handle in &shader.textures {
            writeln!(setup, "{p}z{handle}: vec4u,").unwrap();
            writeln!(globals, "@group(0) @binding({at}) var {p}t{handle}: texture_2d<f32>;").unwrap();
            writeln!(globals, "@group(0) @binding({}) var {p}s{handle}: sampler;", at + 1).unwrap();
            bindings.push(Binding::Texture { stage, handle });
            at += 2;
        }
    }
    write!(w, "{setup}}}\n@group(0) @binding(0) var<uniform> u: Setup;\n{globals}{HELPERS}").unwrap();

    let passed = vectors(&fragment.reads);
    writeln!(w, "struct Passed {{\n@builtin(position) position: vec4f,").unwrap();
    for (location, i) in passed.iter().enumerate() {
        let how = match i {
            i if fragment.flat.contains(i) => "@interpolate(flat) ",
            i if fragment.linear.contains(i) => "@interpolate(linear) ",
            _ => "",
        };
        writeln!(w, "@location({location}) {how}in{i}: vec4f,").unwrap();
    }
    writeln!(w, "}}").unwrap();

    let attributes: Vec<u32> = vectors(&vertex.reads).into_iter().collect();
    let numbered = std::iter::once("@builtin(vertex_index) index: u32".to_string());
    let inputs: Vec<_> = numbered.chain(attributes.iter().map(|i| format!("@location({i}) in{i}: vec4u"))).collect();
    writeln!(w, "@vertex fn vertex({}) -> Passed {{", inputs.join(", ")).unwrap();
    vertex.locals(&mut w);
    let wanted = passed.iter().flat_map(|i| (0..4).map(move |c| GENERIC + i * 16 + c * 4));
    let outputs: BTreeSet<u32> = vertex.writes.iter().copied().chain(wanted).chain((0..4).map(|c| POSITION + c * 4)).collect();
    for o in outputs {
        // What a program does not write is 0, 0, 0, 1.
        writeln!(w, "var o{o} = {};", if o % 16 == 12 { "0x3f800000u" } else { "0u" }).unwrap();
    }
    let vector = |at: u32| format!("bitcast<vec4f>(vec4u(o{}, o{}, o{}, o{}))", at, at + 4, at + 8, at + 12);
    let mut exit = format!("{{ var q: Passed;\nlet p = {};\n", vector(POSITION));
    exit += "q.position = vec4f(p.xyz * u.scale.xyz + u.offset.xyz * p.w, p.w);\n";
    for i in &passed {
        writeln!(exit, "q.in{i} = {};", vector(GENERIC + i * 16)).unwrap();
    }
    exit += "return q; }";
    w += &vertex.body.replace(EXIT, &exit);
    w += "}\n";

    let colors = fragment.color_registers().map(|(target, _)| target as usize + 1).max().unwrap_or(0);
    writeln!(w, "struct Results {{").unwrap();
    (0..colors).for_each(|i| writeln!(w, "@location({i}) color{i}: vec4f,").unwrap());
    if fragment.writes_depth || colors == 0 {
        writeln!(w, "@builtin(frag_depth) depth: f32,").unwrap();
    }
    writeln!(w, "}}\n@fragment fn fragment(passed: Passed, @builtin(front_facing) facing: bool) -> Results {{").unwrap();
    writeln!(w, "let position = passed.position;").unwrap();
    passed.iter().for_each(|i| writeln!(w, "let in{i} = passed.in{i};").unwrap());
    fragment.locals(&mut w);
    let mut exit = String::from("{ var q: Results;\n");
    let mut next = 0;
    for (target, component) in fragment.color_registers() {
        writeln!(exit, "q.color{target}[{component}] = bitcast<f32>(r{next});").unwrap();
        next += 1;
    }
    if fragment.writes_depth {
        // After a sample mask, whether there is one or not.
        writeln!(exit, "q.depth = bitcast<f32>(r{});", next + 1).unwrap();
    } else if colors == 0 {
        exit += "q.depth = position.z;\n";
    }
    exit += "return q; }";
    w += &fragment.body.replace(EXIT, &exit);
    w += "}\n";
    Program { wgsl: w, bindings, attributes, colors }
}
