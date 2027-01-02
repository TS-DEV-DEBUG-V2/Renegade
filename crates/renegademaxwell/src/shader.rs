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

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

use crate::render::{Compare, Format, Kind, Shape};

mod compute;
mod doubles;
mod endless;
mod feedback;
mod gather;
mod geometry;
mod halves;
mod images;
mod memory;
mod origin;
mod pair;
mod points;
mod quiet;
mod rare;
mod roots;
mod sprites;
mod summary;
mod switches;
mod tessellation;
mod video;
#[cfg(test)]
mod layer_tests;
#[cfg(test)]
mod more_tests;
#[cfg(test)]
mod tests;

pub use compute::{link_compute, Group};
pub use feedback::{link_feedback, Recorded, GROUP as FEEDBACK_GROUP, HEADER as FEEDBACK_HEADER};
pub use geometry::{attributes, corners, Geometry};
pub use images::{is_image, Image};
pub use origin::{Origin, VERSION as ORIGINS};
pub use pair::translate_pair;
pub use points::Point;
pub use sprites::{sprite_code, SPRITE_WORDS};
pub use tessellation::{Grid, Tessellation, HEAD};

/// Before the instructions.
pub const HEADER_SIZE: usize = 0x50;
/// The register that is always zero, and the predicate that is always true.
const ZERO: u8 = 255;
const TRUE: u8 = 7;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Stage {
    Vertex,
    /// Those that make a grid out of patches.
    Control,
    Evaluation,
    Geometry,
    Fragment,
    Compute,
}

/// Where a shader finds the numbers of a texture and its sampler.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Handle {
    /// The constant buffer, or `None` for the one that the program says is for textures.
    pub buffer: Option<u32>,
    pub word: u32,
    /// Buffer and word of the sampler, if it has a place of its own.
    pub sampler: Option<(u32, u32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sampling {
    /// Only reads single pixels.
    None,
    Plain,
    Compare,
}

/// A texture as a shader uses it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Texture {
    pub handle: Handle,
    pub shape: Shape,
    sampling: Sampling,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    /// With the level that fits the size on the screen.
    Auto,
    Level,
    Bias,
    /// With the changes from pixel to pixel.
    Slope,
    /// One component of the 4 pixels around a place.
    Gather(u32),
    Fetch,
    Size,
}

/// One way in which a shader gets something out of a texture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Sample {
    /// Its place in the list.
    texture: usize,
    action: Action,
    has_offset: bool,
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
    pub textures: Vec<Texture>,
    samples: Vec<Sample>,
    /// Words of local memory.
    local: u32,
    pub images: Vec<Image>,
    global: memory::Accesses,
    shared: memory::Accesses,
    /// What it does with storage buffers that it is clear about, by where their addresses are.
    rooted: BTreeMap<(u32, u32), memory::Accesses>,
    /// Words of constant buffers at known places that it reads.
    loaded: BTreeSet<(u32, u32)>,
    /// Which components of each color it writes, 4 bits each.
    colors: u32,
    writes_depth: bool,
    /// Only for geometry programs.
    pub geometry: Option<Geometry>,
    /// Whether it calculates with floats of 64 bits.
    doubles: bool,
    /// The first part of a vertex program, and what it leaves for the second one.
    is_first: bool,
    between: BTreeSet<u32>,
    /// What control and evaluation programs have for a whole patch, and how many corners the first ones make.
    patch: BTreeSet<u32>,
    threads: u32,
    /// Whether a control program looks at corners that it makes.
    reads_made: bool,
    summary: summary::Kept,
    /// Bytes that belong to it, with the header.
    pub size: usize,
}

impl Shader {
    /// What runs where a program has no fragment stage, as those that only draw shadows.
    pub fn nothing() -> Shader {
        Shader { body: EXIT.into(), ..Default::default() }
    }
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
    /// Registers that still have what was in constant buffers, by buffer and word.
    known: Known,
}

/// One word of a constant buffer, or two that were joined.
type Constant = ((u32, u32), Option<(u32, u32)>);

fn bits(w: u64, at: u32, count: u32) -> u32 {
    (w >> at) as u32 & ((1u64 << count) - 1) as u32
}

fn bit(w: u64, at: u32) -> bool {
    w >> at & 1 != 0
}

/// What registers hold from constant buffers at some place.
type Known = HashMap<u8, Constant>;

/// Translates a program. `code` starts with the header and may go on after the end.
pub fn translate(stage: Stage, code: &[u8]) -> Result<Shader, String> {
    if let Some(sprite) = sprites::sprite(code) {
        return Ok(sprite);
    }
    translate_after(stage, code, &Shader::default())
}

/// The same for the second part of a program, after the first one.
fn translate_after(stage: Stage, code: &[u8], before: &Shader) -> Result<Shader, String> {
    let words: Vec<u64> = code.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
    if words.len() <= HEADER_SIZE / 8 {
        return Err("it is too short".into());
    }
    let flow = Flow::find(&words)?;
    // Loops first believe that nothing changes in them, and start over with less if it does.
    let mut limits: BTreeMap<usize, Known> = BTreeMap::new();
    const MOST_ROUNDS: usize = 16;
    for _ in 0..MOST_ROUNDS {
        let (shader, wrong) = translate_once(stage, &words, &flow, &limits, before);
        if wrong.is_empty() {
            return shader;
        }
        limits.extend(wrong);
    }
    let nothing = flow.blocks.keys().map(|&start| (start, Known::new())).collect();
    translate_once(stage, &words, &flow, &nothing, before).0
}

/// Also returns the blocks that believed too much, with what they can know at most.
fn translate_once(
    stage: Stage,
    words: &[u64],
    flow: &Flow,
    limits: &BTreeMap<usize, Known>,
    before: &Shader,
) -> (Result<Shader, String>, BTreeMap<usize, Known>) {
    let first = HEADER_SIZE / 8;
    let header = std::array::from_fn(|i| (words[i / 2] >> (i % 2 * 32)) as u32);
    let mut shader = before.clone();
    let mut t = Translator { stage, header, out: &mut shader, known: HashMap::new() };
    if stage == Stage::Fragment {
        t.out.colors = header[18];
        t.out.writes_depth = header[19] & 2 != 0;
        t.color_registers();
    }
    if stage == Stage::Geometry {
        t.out.geometry = Geometry::new(&header);
        if t.out.geometry.is_none() {
            return (Err("it makes unknown primitives".into()), BTreeMap::new());
        }
    }
    if stage == Stage::Control {
        t.out.threads = header[2] >> 24;
    }
    let several = flow.blocks.len() > 1;
    if several {
        t.emit(format_args!("var pc = {first}u;"));
    }
    if !flow.returns.is_empty() {
        t.emit(format_args!("var back: array<u32, {MOST_CALLS}>; var depth = 0u;"));
    }
    if flow.goes_back {
        t.start_loop();
    }
    let mut sources: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (&start, block) in &flow.blocks {
        for to in [block.taken, block.next].into_iter().flatten() {
            sources.entry(to).or_default().push(start);
        }
        if block.way == Way::Return {
            // It could go back to any of them.
            flow.returns.iter().for_each(|&to| sources.entry(to).or_default().push(start));
        }
        if let Way::Switch(at) = block.way {
            flow.blocks.range(at..).for_each(|(&to, _)| sources.entry(to).or_default().push(start));
        }
    }
    let common = |all: &mut dyn Iterator<Item = &Known>| {
        let mut known = all.next().cloned().unwrap_or_default();
        all.for_each(|other| roots::keep_common(&mut known, other));
        known
    };
    let mut starts: BTreeMap<usize, Known> = BTreeMap::new();
    let mut ends: BTreeMap<usize, Known> = BTreeMap::new();
    let mut error = None;
    for (&start, block) in &flow.blocks {
        if several {
            let from = sources.get(&start).map_or(&[][..], |s| s);
            let mut known = common(&mut from.iter().filter_map(|s| ends.get(s)).chain(limits.get(&start)));
            if start == first {
                known.clear();
            }
            starts.insert(start, known.clone());
            t.known = known;
            t.emit(format_args!("if (pc == {start}u) {{"));
        }
        for at in (start..block.end).filter(|&at| is_code(at)) {
            let w = words[at];
            if let Step::Prepare(to) = Step::new(w, at) {
                t.emit(format_args!("{}", going_back_to(to)));
                continue;
            }
            if t.instruction(w).is_none() && error.is_none() {
                error = Some(format!("instruction {w:016x} at {:#x} is not known", at * 8));
            }
        }
        if several {
            ends.insert(start, t.known.clone());
            let condition = t.condition(block.condition);
            match (block.taken, block.next) {
                (Some(to), next) if matches!(block.way, Way::Call(_)) => {
                    let Way::Call(after) = block.way else { unreachable!("it was just looked at") };
                    let otherwise = next.unwrap_or(to);
                    t.emit(format_args!("if ({condition}) {{ {} pc = {to}u; }} else {{ pc = {otherwise}u; }}", going_back_to(after)));
                }
                (_, next) if matches!(block.way, Way::Switch(_)) => {
                    let Way::Switch(at) = block.way else { unreachable!("it was just looked at") };
                    let places: Vec<usize> = flow.blocks.range(at..).map(|b| *b.0).collect();
                    t.emit_switch(words[at], at, &places, &condition, next);
                }
                (_, next) if block.way == Way::Return => {
                    t.emit(format_args!("if ({condition}) {{ if (depth == 0u) {{ {EXIT} }}"));
                    t.emit(format_args!("depth -= 1u; pc = back[depth % {MOST_CALLS}u]; }}"));
                    if let Some(next) = next {
                        t.emit(format_args!("else {{ pc = {next}u; }}"));
                    }
                }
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
    let mut wrong = BTreeMap::new();
    for (start, believed) in starts {
        let real = common(&mut sources.get(&start).into_iter().flatten().filter_map(|s| ends.get(s)));
        if believed.iter().any(|(r, constant)| real.get(r) != Some(constant)) {
            let mut left = believed;
            roots::keep_common(&mut left, &real);
            wrong.insert(start, left);
        }
    }
    (error.map_or(Ok(shader), Err), wrong)
}

/// Every fourth word tells the hardware how to schedule the next three.
fn is_code(at: usize) -> bool {
    (at - HEADER_SIZE / 8) % 4 != 0
}

/// How deep functions can be inside of each other.
const MOST_CALLS: usize = 8;

/// Remembers where the next return goes.
fn going_back_to(place: usize) -> String {
    format!("back[depth % {MOST_CALLS}u] = {place}u; depth += 1u;")
}

/// How a block goes to the one that is taken.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Jump,
    /// The function there comes back to this place.
    Call(usize),
    /// To wherever the function was called from.
    Return,
    /// To where a register says, with the place of the jump itself.
    Switch(usize),
}

/// A run of instructions that are always executed together. Places are counted in words.
struct Block {
    end: usize,
    /// Where it goes if its condition holds, and otherwise.
    taken: Option<usize>,
    next: Option<usize>,
    condition: u32,
    way: Way,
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
    /// Places that functions return to.
    returns: BTreeSet<usize>,
}

/// What an instruction does to the flow.
enum Step {
    Go,
    /// Remembers a place, by the kind of instruction that goes there.
    Push(Return, usize),
    Pop(Return),
    Jump(usize),
    Call(usize),
    /// The next return goes there.
    Prepare(usize),
    Return,
    Exit,
    /// To where a register says.
    Switch,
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
            let place = (at as i64 + 1 + offset as i64 / 8) as usize;
            if place > HEADER_SIZE / 8 && !is_code(place) { place + 1 } else { place }
        };
        match (w >> 48) as u32 & 0xfff0 {
            0xe290 => Step::Push(Return::Sync, target()),
            0xe2a0 => Step::Push(Return::Break, target()),
            0xe2b0 => Step::Push(Return::Continue, target()),
            0xf0f0 if w >> 51 & 1 != 0 => Step::Pop(Return::Sync),
            0xe340 => Step::Pop(Return::Break),
            0xe350 => Step::Pop(Return::Continue),
            0xe240 => Step::Jump(target()),
            0xe250 => Step::Switch,
            0xe260 => Step::Call(target()),
            0xe270 => Step::Prepare(target()),
            0xe320 => Step::Return,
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
        let mut returns = BTreeSet::new();
        // Where a register says how it goes on. These are looked at when nothing else is left, the last ones first.
        let mut switches: BTreeMap<usize, Vec<(Return, usize)>> = BTreeMap::new();
        loop {
            let Some((start, mut places)) = open.pop() else {
                let Some((at, places)) = switches.pop_last() else { break };
                for case in switches::cases(words, at, &places, &entries) {
                    if !entries.contains(&case) {
                        entries.insert(case);
                        open.push((case, places.clone()));
                    }
                }
                continue;
            };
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
                let mut way = Way::Jump;
                let to = match Step::new(w, at) {
                    Step::Push(kind, target) => {
                        places.push((kind, target));
                        at += 1;
                        continue;
                    }
                    Step::Prepare(target) => {
                        goes_back = true;
                        returns.insert(target);
                        entries.insert(target);
                        open.push((target, places.clone()));
                        at += 1;
                        continue;
                    }
                    _ if never => None,
                    Step::Call(target) => {
                        let after = if is_code(at + 1) { at + 1 } else { at + 2 };
                        goes_back = true;
                        way = Way::Call(after);
                        returns.insert(after);
                        entries.insert(after);
                        open.push((after, places.clone()));
                        Some((target, places.clone()))
                    }
                    Step::Return => {
                        goes_back = true;
                        let after = if is_code(at + 1) { at + 1 } else { at + 2 };
                        let next = (!always).then_some(after);
                        if let Some(next) = next {
                            entries.insert(next);
                            open.push((next, places.clone()));
                        }
                        break Block { end: at + 1, taken: None, next, condition, way: Way::Return };
                    }
                    Step::Switch => {
                        let after = if is_code(at + 1) { at + 1 } else { at + 2 };
                        let next = (!always).then_some(after);
                        if let Some(next) = next {
                            entries.insert(next);
                            open.push((next, places.clone()));
                        }
                        switches.insert(at, places);
                        break Block { end: at + 1, taken: None, next, condition, way: Way::Switch(at) };
                    }
                    Step::Exit if always => break Block { end: at + 1, taken: None, next: None, condition, way },
                    Step::Jump(target) => Some((target, places.clone())),
                    Step::Pop(kind) => {
                        let index = places.iter().rposition(|p| p.0 == kind).ok_or("it returns to nowhere")?;
                        Some((places[index].1, places[..index].to_vec()))
                    }
                    _ => None,
                };
                at += 1;
                if let Some((target, there)) = to {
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
                        break Block { end: at, taken: Some(target), next: Some(next), condition, way };
                    }
                    break Block { end: at, taken: Some(target), next: None, condition, way };
                }
            };
            blocks.insert(start, block);
        }
        // Some blocks run into the middle of others. Cut them there.
        let mut cut = BTreeMap::new();
        for (start, block) in blocks {
            match entries.range(start + 1..block.end).next() {
                Some(&entry) => cut.insert(start, Block { end: entry, taken: None, next: Some(entry), condition: ALWAYS, way: Way::Jump }),
                None => cut.insert(start, block),
            };
        }
        Ok(Flow { blocks: cut, goes_back, returns })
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
            self.known.remove(&(r as u8));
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
        self.out.loaded.insert((buffer, offset / 4));
        format!("{}{buffer}[{}][{}]", self.prefix('c'), offset / 16, offset / 4 % 4)
    }

    fn prefix(&self, kind: char) -> String {
        let stage = match self.stage {
            Stage::Vertex => 'v',
            Stage::Control => 'h',
            Stage::Evaluation => 'e',
            Stage::Geometry => 'g',
            Stage::Fragment => 'f',
            Stage::Compute => 'c',
        };
        format!("{stage}{kind}")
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
        if always {
            return self.follow(w);
        }
        let condition = self.predicate(guard, not);
        self.emit(format_args!("if ({condition}) {{"));
        let before = self.known.clone();
        self.follow(w)?;
        self.emit(format_args!("}}"));
        // It may not have run.
        roots::keep_common(&mut self.known, &before);
        Some(())
    }

    /// An instruction, after which the start of an address is still known.
    fn follow(&mut self, w: u64) -> Option<()> {
        let after = roots::after(w, &self.known);
        self.operation(w)?;
        let dst = bits(w, 0, 8) as u8;
        if let Some(constant) = after.filter(|_| dst != ZERO) {
            self.known.entry(dst).or_insert(constant);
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
                self.set_float(dst, &times(bits(w, 44, 2), &x, &format!("({y})")), sat);
                return Some(());
            }
            // Range reduction for sines and powers, which the host does itself.
            Some(0x90) => {
                let y = self.second_float(w);
                self.set_float(dst, &modified(y, bit(w, 49), bit(w, 45)), false);
                return Some(());
            }
            // Whole numbers.
            Some(kind @ (0x00 | 0x08 | 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38 | 0x40 | 0x48 | 0xc0 | 0xe0)) => {
                return self.integer_operation(w, kind);
            }
            // The middle of a number of 64 bits, moved to the right.
            Some(0xf8) => {
                let (x, y, z) = (self.reg(a), self.second_integer(w), self.reg(bits(w, 39, 8)));
                self.set(dst, &format!("shifted({x}, {z}, {y})"));
                return Some(());
            }
            // From whole numbers to floats, and back.
            Some(0xb8) if matches!(bits(w, 8, 2), 1 | 2) && bits(w, 10, 2) < 3 => {
                let y = self.second_integer(w);
                let (size, signed) = (8 << bits(w, 10, 2), bit(w, 13));
                let from = bits(w, 41, 2) * 8;
                let y = if signed { format!("bitcast<i32>({y})") } else { y };
                let y = if size < 32 { format!("extractBits({y}, {from}u, {size}u)") } else { y };
                let y = modified(format!("f32({y})"), bit(w, 49), bit(w, 45));
                if bits(w, 8, 2) == 1 {
                    self.set(dst, &format!("pack2x16float(vec2f({y}, 0.0))"));
                } else {
                    self.set_float(dst, &y, false);
                }
                return Some(());
            }
            Some(0xb0) if bits(w, 8, 2) < 3 && matches!(bits(w, 10, 2), 1 | 2) => {
                let y = if bits(w, 10, 2) == 1 {
                    format!("unpack2x16float({})[{}]", self.second(w), bits(w, 41, 1))
                } else {
                    self.second_float(w)
                };
                let y = modified(y, bit(w, 49), bit(w, 45));
                let function = ["round", "floor", "ceil", "trunc"][bits(w, 39, 2) as usize];
                // Too large numbers become the largest one, and what is not a number becomes zero.
                let (kind, least, most, end) = match (bit(w, 12), bits(w, 8, 2)) {
                    (true, 0) => ("i32", "-128.0", "128.0", "127u"),
                    (true, 1) => ("i32", "-32768.0", "32768.0", "32767u"),
                    (true, _) => ("i32", "-2147483648.0", "2147483648.0", "0x7fffffffu"),
                    (false, 0) => ("u32", "0.0", "256.0", "255u"),
                    (false, 1) => ("u32", "0.0", "65536.0", "65535u"),
                    (false, _) => ("u32", "0.0", "4294967296.0", "0xffffffffu"),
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
                if w >> 60 == 4 {
                    self.known.insert(dst as u8, ((bits(w, 34, 5), bits(w, 20, 14)), None));
                }
                return Some(());
            }
            Some(0xa0) => {
                let (x, y) = (self.reg(a), self.second(w));
                let p = self.predicate(bits(w, 39, 3), bit(w, 42));
                self.set(dst, &format!("select({y}, {x}, {p})"));
                return Some(());
            }
            // From and to floats of 16 bits.
            Some(0xa8) if bits(w, 8, 2) == 2 && bits(w, 10, 2) == 1 => {
                let y = self.second(w);
                let y = modified(format!("unpack2x16float({y})[{}]", bits(w, 41, 1)), bit(w, 49), bit(w, 45));
                self.set_float(dst, &y, sat);
                return Some(());
            }
            Some(0xa8) if bits(w, 8, 2) == 1 && bits(w, 10, 2) == 2 => {
                let y = self.second_float(w);
                let y = modified(y, bit(w, 49), bit(w, 45));
                self.set(dst, &format!("pack2x16float(vec2f({y}, 0.0))"));
                return Some(());
            }
            Some(0xa8) if bits(w, 8, 2) == 1 && bits(w, 10, 2) == 1 => {
                let y = self.second(w);
                let y = modified(format!("unpack2x16float({y})[{}]", bits(w, 41, 1)), bit(w, 49), bit(w, 45));
                let y = if sat { format!("clamp({y}, 0.0, 1.0)") } else { y };
                self.set(dst, &format!("pack2x16float(vec2f({y}, 0.0))"));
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
                self.set_float(dst, &format!("({} + {z})", times(bits(w, 53, 2), &x, &y)), sat);
            }
            0x0c00..=0x0dff if !bit(w, 52) => {
                // The addend is what the result replaces.
                let (x, z) = (self.float(a), modified(self.float(dst), false, bit(w, 57)));
                let y = modified(format!("bitcast<f32>(zero | {:#x}u)", bits(w, 20, 32)), false, bit(w, 56));
                self.set_float(dst, &format!("({} + {z})", times(bits(w, 53, 2), &x, &y)), bit(w, 55));
            }
            // Additions, products and logic with an immediate of 32 bits.
            0x0800..=0x0bff if !bit(w, 52) => {
                let x = self.float(a);
                let x = modified(x, bit(w, 54), bit(w, 56));
                let y = format!("bitcast<f32>(zero | {:#x}u)", bits(w, 20, 32));
                let y = modified(y, bit(w, 57), bit(w, 53));
                self.set_float(dst, &format!("({x} + {y})"), false);
            }
            0x1e00..=0x1eff if !bit(w, 52) => {
                let (x, y) = (self.float(a), format!("bitcast<f32>(zero | {:#x}u)", bits(w, 20, 32)));
                self.set_float(dst, &times(bits(w, 53, 2), &x, &y), bit(w, 55));
            }
            0x1c00..=0x1dff if bits(w, 52, 3) == 0 => {
                let x = self.reg(a);
                self.set(dst, &format!("({} + {:#x}u)", opposite(x, bit(w, 56)), bits(w, 20, 32)));
            }
            0x0400..=0x07ff if !bit(w, 52) && !bit(w, 57) => {
                let (x, y) = (self.reg(a), format!("{:#x}u", bits(w, 20, 32)));
                self.set(dst, &logic(bits(w, 53, 2), &inverted(x, bit(w, 55)), &inverted(y, bit(w, 56))));
            }
            0x1f00..=0x1fff => {
                let (x, y) = (self.reg(a), format!("{:#x}u", bits(w, 20, 32)));
                self.set(dst, &product(&x, &y, bit(w, 53), bit(w, 54), bit(w, 55)));
            }
            0x5a00..=0x5a7f | 0x4a00..=0x4a7f | 0x5200..=0x527f | 0x3400..=0x347f | 0x3500..=0x357f => {
                let x = self.reg(a);
                let (y, z) = if top >> 8 == 0x52 {
                    (self.reg(bits(w, 39, 8)), self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4))
                } else {
                    (self.second_integer(w), self.reg(bits(w, 39, 8)))
                };
                let value = product(&x, &y, bit(w, 54), bit(w, 48), bit(w, 53));
                let (value, z) = (opposite(value, bit(w, 51)), opposite(z, bit(w, 52)));
                self.set(dst, &format!("({value} + {z})"));
            }
            // A shifted number and another one.
            0x5bd0..=0x5bd7 | 0x4bd0..=0x4bd7 | 0x36d0..=0x36d7 | 0x37d0..=0x37d7 => {
                let (x, y) = (self.reg(a), self.second_integer(w));
                let x = format!("({x} << {}u)", bits(w, 39, 5));
                self.add(w, x, bit(w, 45), y, false, bit(w, 46));
            }
            0x5bd8..=0x5bdf | 0x1800..=0x1bff => {
                let registers = top >> 8 == 0x5b;
                let (x, y, z) = (self.reg(a), self.second_of(w, registers), self.reg(bits(w, 39, 8)));
                let (by, negative) = if registers { (bits(w, 28, 5), bit(w, 37)) } else { (bits(w, 51, 5), bit(w, 56)) };
                if by == 0 {
                    return None;
                }
                self.emit(format_args!("{{ let low = {x}; let high = {z};"));
                // The upper half of the shifted number.
                let x = format!("(low >> {}u | high << {by}u)", 32 - by);
                self.add(w, x, negative, y, false, bit(w, 38) && registers);
                self.emit(format_args!("}}"));
            }
            // Puts bits into a number.
            0x5bf0..=0x5bf7 | 0x4bf0..=0x4bf7 | 0x53f0..=0x53f7 | 0x36f0..=0x36f7 | 0x37f0..=0x37f7 => {
                let (x, (mut y, z)) = (self.reg(a), self.three(w));
                if w >> 60 == 3 {
                    y = format!("{:#x}u", integer(w));
                }
                self.set(dst, &format!("insertBits({z}, {x}, min({y} & 255u, 31u), min({y} >> 8u & 255u, 32u))"));
            }
            // The middle of a number of 64 bits, moved to the left.
            0x5bf8..=0x5bff | 0x36f8..=0x36ff | 0x37f8..=0x37ff => {
                let (x, y, z) = (self.reg(a), self.second_integer(w), self.reg(bits(w, 39, 8)));
                self.set(dst, &format!("shifted_left({x}, {z}, {y})"));
            }
            // Any logic of three numbers, by a table.
            0x5be0..=0x5be7 | 0x0200..=0x03ff | 0x3c00..=0x3fff => {
                let registers = top >> 8 == 0x5b;
                let (x, y, z) = (self.reg(a), self.second_of(w, registers), self.reg(bits(w, 39, 8)));
                let y = if w >> 60 == 3 { format!("{:#x}u", integer(w)) } else { y };
                let table = if registers { bits(w, 28, 8) } else { bits(w, 48, 8) };
                let term = |i: u32| {
                    let part = |v: &str, bit: u32| inverted(v.to_string(), i >> bit & 1 == 0);
                    format!("({} & {} & {})", part(&x, 2), part(&y, 1), part(&z, 0))
                };
                let value = match table {
                    0 => "0u".to_string(),
                    0xff => "0xffffffffu".to_string(),
                    0x80 => format!("({x} & {y} & {z})"),
                    0xfe => format!("({x} | {y} | {z})"),
                    0x96 => format!("({x} ^ {y} ^ {z})"),
                    0xc0 => format!("({x} & {y})"),
                    0xfc => format!("({x} | {y})"),
                    _ => (0..8).filter(|i| table >> i & 1 != 0).map(term).collect::<Vec<_>>().join(" | "),
                };
                self.emit(format_args!("{{ let v = {value};"));
                if registers && bits(w, 48, 3) as u8 != TRUE {
                    let test = ["false", "true", "v == 0u", "v != 0u"][bits(w, 36, 2) as usize];
                    let p = self.predicate(bits(w, 48, 3), false);
                    self.emit(format_args!("{p} = {test};"));
                }
                self.set(dst, "v");
                self.flags_of(bit(w, 47), "v");
                self.emit(format_args!("}}"));
            }
            // Memory of the program's own.
            0xef40..=0xef47 | 0xef50..=0xef57 if matches!(bits(w, 48, 3), 4..=6) => {
                const MOST: u32 = 4096;
                let words = (self.header[1] & 0xff_ffff) / 4 + (self.header[2] & 0xff_ffff) / 4;
                // Compute programs have no header to say it.
                let words = if self.stage == Stage::Compute { MOST } else { words };
                self.out.local = words.clamp(64, MOST).max(self.out.local);
                let from = (bits(w, 20, 24) << 8) as i32 >> 8;
                let x = self.reg(a);
                self.emit(format_args!("{{ let at = ({x} + {:#x}u) / 4u;", from as u32));
                for i in 0..1 << (bits(w, 48, 3) - 4) {
                    let place = format!("local[(at + {i}u) % {}u]", self.out.local);
                    if top & 0x10 == 0 {
                        self.set(dst + i, &place);
                    } else {
                        let value = if dst as u8 == ZERO { "0u".into() } else { self.reg(dst + i) };
                        self.emit(format_args!("{place} = {value};"));
                    }
                }
                self.emit(format_args!("}}"));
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
                self.set_float(dst, &format!("({x} + {function}({x}) * towards(passed.position[{side}]))"), false);
            }
            0x50f8..=0x50ff if self.stage == Stage::Fragment => {
                let (x, y) = (self.float(a), self.float(bits(w, 20, 8)));
                self.set_float(dst, &format!("signed_sum({x}, {y}, {:#x}u, passed.position)", bits(w, 28, 8)), false);
            }
            // Reading a constant whose place is computed.
            0xef90..=0xef97 if bits(w, 44, 2) == 0 && matches!(bits(w, 48, 3), 4 | 5) => {
                let from = (bits(w, 20, 16) << 16) as i32 >> 16;
                let buffer = bits(w, 36, 5);
                if a as u8 == ZERO && from >= 0 && from % 4 == 0 {
                    for i in 0..bits(w, 48, 3) - 3 {
                        let value = self.constant(buffer, from as u32 + i * 4);
                        self.set(dst + i, &value);
                        self.known.insert((dst + i) as u8, ((buffer, from as u32 / 4 + i), None));
                    }
                    return Some(());
                }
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
                if matches!(bits(w, 20, 4), 6 | 7) {
                    self.double_function(dst, bits(w, 20, 4) == 7, &x);
                    return Some(());
                }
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
                let z = format!("bitcast<f32>({z})");
                let compared = compare(bits(w, 48, 4), &z, "0.0");
                self.set(dst, &format!("select({y}, {x}, {compared})"));
            }
            // Loading and storing attributes.
            0xefd8..=0xefdf if a as u8 == ZERO => {
                for i in 0..=bits(w, 47, 2) {
                    let at = bits(w, 20, 10) + i * 4;
                    let value = match self.stage {
                        Stage::Geometry => self.read_vertex(at, bits(w, 39, 8))?,
                        Stage::Control | Stage::Evaluation => self.read_patch(at, w)?,
                        _ => self.read(at)?,
                    };
                    self.set(dst + i, &value);
                }
            }
            0xeff0..=0xeff7 if a as u8 == ZERO && !matches!(self.stage, Stage::Fragment | Stage::Compute) => {
                for i in 0..=bits(w, 47, 2) {
                    let at = bits(w, 20, 10) + i * 4;
                    let source = if dst as u8 == ZERO { "0u".into() } else { self.reg(dst + i) };
                    let to = if self.stage == Stage::Control { self.patch_output(at, w)? } else { self.output(at) };
                    self.emit(format_args!("{to} = {source};"));
                }
            }
            0xe000..=0xe0ff if a as u8 == ZERO && self.stage == Stage::Fragment => {
                self.interpolate(w)?;
            }
            _ if top & 0xf838 == 0xc038 || top & 0xfff8 == 0xdeb8 => self.long_sample(w, top >> 8 == 0xde)?,
            0xd000..=0xd1ff | 0xd800..=0xd9ff => self.short_sample(w)?,
            0xd200..=0xd3ff | 0xda00..=0xdbff => self.short_fetch(w)?,
            _ if top & 0xffc0 == 0xdf00 || top & 0xffc0 == 0xdf80 => self.short_gather(w)?,
            _ if top & 0xfc38 == 0xc838 || top & 0xfff8 == 0xdef8 => self.gather(w, top >> 8 == 0xde)?,
            _ if top & 0xfe38 == 0xdc38 => self.fetch(w, bit(w, 56))?,
            _ if top & 0xffb8 == 0xde38 => self.sloped_sample(w, bit(w, 54))?,
            0xdf48..=0xdf57 => self.texture_size(w, bit(w, 52))?,
            // Which level would be used.
            0xdf58..=0xdf67 => self.level_of(w, top >= 0xdf60)?,
            // Hosts do not allow anything after one that always happens.
            0xe330..=0xe33f if bits(w, 0, 4) == 15 => self.emit(format_args!("if (true) {{ discard; }}")),
            0xe330..=0xe33f => self.when(w, "discard;"),
            0xe300..=0xe30f => self.when(w, EXIT),
            // Nothing to do, or done by the flow between blocks.
            0x50b0..=0x50bf | 0xe240..=0xe25f | 0xe260..=0xe26f | 0xe290..=0xe2bf | 0xe320..=0xe32f | 0xe340..=0xe35f | 0xf0f0..=0xf0ff => {}
            // Those of a patch run one after the other, so there is nobody to wait for.
            0xf0a8..=0xf0af if self.stage == Stage::Control => {}
            _ if matches!(self.stage, Stage::Geometry | Stage::Control) && self.geometry_operation(w, top).is_some() => {}
            _ if self.double_operation(w, top).is_some() => {}
            _ if self.rare_operation(w, top).is_some() => {}
            _ if self.quiet_operation(w, top).is_some() => {}
            _ if self.half_operation(w, top).is_some() => {}
            _ if self.video_operation(w, top).is_some() => {}
            _ => self.memory_operation(w, top)?,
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

    /// The second operand of instructions that have two forms, of which only one is a register.
    fn second_of(&mut self, w: u64, is_register: bool) -> String {
        if is_register {
            self.reg(bits(w, 20, 8))
        } else {
            self.constant(bits(w, 34, 5), bits(w, 20, 14) * 4)
        }
    }

    /// Writing to the zero register discards the result, but the flags still
    /// describe the calculation. Reading the destination back would give zero.
    fn set_integer(&mut self, dst: u32, value: &str, flags: bool) {
        if flags {
            self.emit(format_args!("{{ let v = {value};"));
            self.set(dst, "v");
            self.flags_of(true, "v");
            self.emit(format_args!("}}"));
        } else {
            self.set(dst, value);
        }
    }

    /// Keeps what programs may ask about a result, if they said that they would.
    fn flags_of(&mut self, wanted: bool, value: &str) {
        if wanted {
            self.out.flags = true;
            self.emit(format_args!("none = {value} == 0u; negative = {value} >> 31u != 0u;"));
        }
    }

    /// A sum, which can take the carry of the last one and leave one.
    fn add(&mut self, w: u64, x: String, minus_x: bool, y: String, minus_y: bool, takes_carry: bool) {
        let leaves_carry = bit(w, 47);
        let dst = bits(w, 0, 8);
        if !takes_carry && !leaves_carry {
            return self.set(dst, &format!("({} + {})", opposite(x, minus_x), opposite(y, minus_y)));
        }
        self.out.flags = true;
        let one = if takes_carry { "u32(carry)".into() } else { format!("{}u", (minus_x || minus_y) as u32) };
        self.emit(format_args!("{{ let s = sum({}, {}, {one});", inverted(x, minus_x), inverted(y, minus_y)));
        self.set(dst, "s.x");
        if leaves_carry {
            self.emit(format_args!("carry = s.y != 0u;"));
            self.flags_of(true, "s.x");
        }
        self.emit(format_args!("}}"));
    }

    fn integer_operation(&mut self, w: u64, kind: u32) -> Option<()> {
        let a = bits(w, 8, 8);
        let (x, y) = (self.reg(a), self.second_integer(w));
        let signed = bit(w, 48);
        let dst = bits(w, 0, 8);
        let value = match kind {
            // Part of a number, with its place in the lowest byte and its size in the next.
            0x00 => {
                let x = if bit(w, 40) { format!("reverseBits({x})") } else { x };
                let x = if signed { format!("bitcast<i32>({x})") } else { x };
                format!("u32(extractBits({x}, min({y} & 255u, 31u), min({y} >> 8u & 255u, 32u)))")
            }
            0x08 => format!("countOneBits({})", inverted(y, bit(w, 40))),
            0x10 => {
                let (minus_x, minus_y) = (bit(w, 49), bit(w, 48));
                if minus_x && minus_y {
                    // Both signs together mean one more.
                    self.set(dst, &format!("({x} + {y} + 1u)"));
                } else {
                    self.add(w, x, minus_x, y, minus_y, bit(w, 43));
                }
                return Some(());
            }
            0x18 => {
                let x = format!("({x} << {}u)", bits(w, 39, 5));
                self.add(w, x, bit(w, 49), y, bit(w, 48), false);
                return Some(());
            }
            0x20 if bits(w, 43, 2) == 0 => {
                let least = self.predicate(bits(w, 39, 3), bit(w, 42));
                let of = |x: String| if signed { format!("bitcast<i32>({x})") } else { x };
                let (x, y) = (of(x), of(y));
                format!("u32(select(max({x}, {y}), min({x}, {y}), {least}))")
            }
            0x28 => {
                let x = if bit(w, 40) { format!("reverseBits({x})") } else { x };
                let by = if bit(w, 39) { format!("({y} & 31u)") } else { format!("min({y}, 31u)") };
                // Shifting by 32 or more leaves nothing, or only the sign.
                match (signed, bit(w, 39)) {
                    (true, _) => format!("u32(bitcast<i32>({x}) >> {by})"),
                    (false, true) => format!("({x} >> {by})"),
                    (false, false) => format!("select({x} >> {by}, 0u, {y} > 31u)"),
                }
            }
            // The place of the highest bit, or how far a shift would have to go to bring it to the top.
            0x30 => {
                let y = inverted(y, bit(w, 40));
                let found = if signed { format!("u32(firstLeadingBit(bitcast<i32>({y})))") } else { format!("firstLeadingBit({y})") };
                if bit(w, 41) {
                    format!("select(31u - {found}, 0xffffffffu, {found} == 0xffffffffu)")
                } else {
                    found
                }
            }
            0x38 => product(&x, &y, bit(w, 39), bit(w, 40), bit(w, 41)),
            0x40 if !bit(w, 43) => {
                let joined = bits(w, 41, 2) == 1 && !bit(w, 39) && !bit(w, 40);
                let second = match w >> 60 {
                    5 => self.known.get(&(bits(w, 20, 8) as u8)).copied(),
                    4 => Some(((bits(w, 34, 5), bits(w, 20, 14)), None)),
                    _ => None,
                };
                let together = match (self.known.get(&(a as u8)), second) {
                    (Some(&(one, None)), Some((other, None))) if joined => Some((one, Some(other))),
                    _ => None,
                };
                let (x, y) = (inverted(x, bit(w, 39)), inverted(y, bit(w, 40)));
                let value = logic(bits(w, 41, 2), &x, &y);
                self.emit(format_args!("{{ let v = {value};"));
                let tested = ["false", "true", "v == 0u", "v != 0u"][bits(w, 44, 2) as usize];
                let p = bits(w, 48, 3);
                if p as u8 != TRUE {
                    let p = self.predicate(p, false);
                    self.emit(format_args!("{p} = {tested};"));
                }
                self.set(dst, "v");
                self.flags_of(bit(w, 47), "v");
                self.emit(format_args!("}}"));
                if let Some(together) = together.filter(|_| dst as u8 != ZERO) {
                    self.known.insert(dst as u8, together);
                }
                return Some(());
            }
            0x48 if bit(w, 39) => format!("({x} << ({y} & 31u))"),
            0x48 => format!("select({x} << min({y}, 31u), 0u, {y} > 31u)"),
            // Three at once, of which registers can be halves.
            0xc0 if !bit(w, 47) && !(w >> 60 == 5 && bit(w, 48)) => {
                let z = self.reg(bits(w, 39, 8));
                let registers = w >> 60 == 5;
                let half = |v: String, at: u32| match if registers { bits(w, at, 2) } else { 0 } {
                    1 => format!("({v} & 0xffffu)"),
                    2 => format!("({v} >> 16u)"),
                    _ => v,
                };
                let (x, y, z) = (
                    opposite(half(x, 35), bit(w, 51)),
                    opposite(half(y, 33), bit(w, 50)),
                    opposite(half(z, 31), bit(w, 49)),
                );
                match if registers { bits(w, 37, 2) } else { 0 } {
                    0 => format!("({x} + {y} + {z})"),
                    1 => format!("((({x} + {y}) >> 16u) + {z})"),
                    2 => format!("((({x} + {y}) << 16u) + {z})"),
                    _ => return None,
                }
            }
            // From one size to another.
            0xe0 => {
                let (to, from) = (8 << bits(w, 8, 2), 8 << bits(w, 10, 2));
                let (to_signed, from_signed) = (bit(w, 12), bit(w, 13));
                if to > 32 || from > 32 {
                    return None;
                }
                let at = bits(w, 41, 2) * 8;
                let y = match (from, from_signed) {
                    (32, _) => y,
                    (_, true) => format!("u32(extractBits(bitcast<i32>({y}), {at}u, {from}u))"),
                    _ => format!("extractBits({y}, {at}u, {from}u)"),
                };
                let y = if bit(w, 49) { format!("u32(abs(bitcast<i32>({y})))") } else { y };
                let y = opposite(y, bit(w, 45));
                let (least, most) = match (to_signed, to) {
                    (true, 32) => (i32::MIN as i64, i32::MAX as i64),
                    (true, _) => (-(1i64 << (to - 1)), (1i64 << (to - 1)) - 1),
                    (false, _) => (0, (1i64 << to) - 1),
                };
                if !bit(w, 50) {
                    if to == 32 { y } else { format!("({y} & {most:#x}u)") }
                } else if from_signed {
                    format!("u32(clamp(bitcast<i32>({y}), {}, {}))", least.max(-0x7fff_ffff), most.min(0x7fff_ffff))
                } else {
                    format!("min({y}, {most:#x}u)")
                }
            }
            _ => return None,
        };
        self.set_integer(dst, &value, bit(w, 47));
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

    /// Adds a way to use a texture, and returns the name of the function for it.
    fn sample(&mut self, handle: Handle, shape: Shape, sampling: Sampling, action: Action, has_offset: bool) -> String {
        let texture = Texture { handle, shape, sampling };
        let known = self.out.textures.iter().position(|t| *t == texture);
        let texture = known.unwrap_or_else(|| {
            self.out.textures.push(texture);
            self.out.textures.len() - 1
        });
        let sample = Sample { texture, action, has_offset };
        let known = self.out.samples.iter().position(|s| *s == sample);
        let index = known.unwrap_or_else(|| {
            self.out.samples.push(sample);
            self.out.samples.len() - 1
        });
        format!("{}ample{index}", self.prefix('s'))
    }

    /// A texture by the number in an instruction, or in a register that was loaded from constants.
    fn handle(&mut self, w: u64, register: Option<u32>) -> Option<Handle> {
        let Some(register) = register else {
            return Some(Handle { buffer: None, word: bits(w, 36, 13), sampler: None });
        };
        let &((buffer, word), sampler) = self.known.get(&(register as u8)).filter(|c| !roots::is_moved(**c))?;
        for (buffer, word) in [Some((buffer, word)), sampler].into_iter().flatten() {
            self.constant(buffer, word * 4);
        }
        Some(Handle { buffer: Some(buffer), word, sampler })
    }

    /// Samples with places and numbers from registers, and leaves the 4 results in `t`.
    #[allow(clippy::too_many_arguments)]
    fn emit_sample(
        &mut self,
        handle: Handle,
        shape: Shape,
        action: Action,
        at: &[u32],
        layer: Option<u32>,
        [level, reference, offset]: [Option<u32>; 3],
        slopes: Option<u32>,
    ) {
        let sampling = match (action, reference) {
            (Action::Fetch, _) => Sampling::None,
            (_, Some(_)) => Sampling::Compare,
            _ => Sampling::Plain,
        };
        let action = match action {
            // Only fragments know how large a texture is on the screen.
            Action::Auto | Action::Bias if self.stage != Stage::Fragment => Action::Level,
            action => action,
        };
        let function = self.sample(handle, shape, sampling, action, offset.is_some());
        let is_fetch = action == Action::Fetch;
        let mut places: Vec<String> =
            at.iter().map(|&r| if is_fetch { format!("bitcast<i32>({})", self.reg(r)) } else { self.float(r) }).collect();
        let middle = if is_fetch { "0" } else { "0.5" };
        places.resize(3, middle.into());
        let layer = layer.map_or("0u".into(), |r| format!("({} & 0xffffu)", self.reg(r)));
        let offset = offset.map_or("vec3i()".into(), |r| {
            let r = self.reg(r);
            if matches!(action, Action::Gather(_)) {
                // These have a byte for each number.
                return format!("vec3i(extractBits(vec3<i32>(vec3u({r}, {r} >> 8u, {r} >> 16u)), 0u, 6u))");
            }
            format!("vec3i(extractBits(vec3<i32>(vec3u({r}, {r} >> 4u, {r} >> 8u)), 0u, 4u))")
        });
        let places = places.join(", ");
        if is_fetch {
            let level = level.map_or("0".into(), |r| format!("bitcast<i32>({})", self.reg(r)));
            self.emit(format_args!("{{ let t = {function}(vec3i({places}), {layer}, {level}, {offset});"));
            return;
        }
        let level = level.map_or("0.0".into(), |r| self.float(r));
        let reference = reference.map_or("0.0".into(), |r| self.float(r));
        let [dx, dy] = [0, 1].map(|side| {
            slopes.map_or("vec3f()".into(), |r| {
                let parts: Vec<_> = (0..at.len() as u32).map(|i| self.float(r + i * 2 + side)).collect();
                format!("vec3f({}{})", parts.join(", "), ", 0.0".repeat(3 - at.len()))
            })
        });
        self.emit(format_args!("{{ let t = {function}(vec3f({places}), {layer}, {level}, {reference}, {offset}, {dx}, {dy});"));
    }

    /// Puts the wanted parts of `t` in registers that follow each other.
    fn keep_wanted(&mut self, w: u64) {
        let wanted = (0..4).filter(|c| bit(w, 31 + c));
        for (i, c) in wanted.enumerate() {
            self.set(bits(w, 0, 8) + i as u32, &format!("t[{c}]"));
        }
        self.emit(format_args!("}}"));
    }

    /// Puts parts of `t` in two pairs of registers, or in halves of two registers.
    fn keep_pairs(&mut self, w: u64, components: &[usize], whole: bool) {
        let (first, second) = (bits(w, 0, 8), bits(w, 28, 8));
        if whole {
            for (i, c) in components.iter().enumerate() {
                let to = if i < 2 { first + i as u32 } else { second + i as u32 - 2 };
                self.set(to, &format!("t[{c}]"));
            }
        } else {
            for (pair, to) in components.chunks(2).zip([first, second]) {
                let part = |i: usize| pair.get(i).map_or("0.0".into(), |c| format!("bitcast<f32>(t[{c}])"));
                self.set(to, &format!("pack2x16float(vec2f({}, {}))", part(0), part(1)));
            }
        }
        self.emit(format_args!("}}"));
    }

    /// Texture sampling with all options.
    fn long_sample(&mut self, w: u64, by_register: bool) -> Option<()> {
        let (shape, count) = shape(bits(w, 28, 3))?;
        let mut second = bits(w, 20, 8)..;
        let mut next = |wanted: bool| if wanted { second.next() } else { None };
        let (mode, moves) = if by_register { (bits(w, 37, 3), bit(w, 36)) } else { (bits(w, 55, 3), bit(w, 54)) };
        let handle = next(by_register);
        let handle = self.handle(w, handle)?;
        let action = match mode {
            0 => Action::Auto,
            1 | 3 | 7 => Action::Level,
            2 | 6 => Action::Bias,
            _ => return None,
        };
        let options = [next(mode > 1), next(false), next(moves)];
        let options = [options[0], next(bit(w, 50)), options[2]];
        let mut first = bits(w, 8, 8)..;
        let layer = if shape.has_layers() { first.next() } else { None };
        let at: Vec<u32> = first.take(count).collect();
        self.emit_sample(handle, shape, action, &at, layer, options, None);
        self.keep_wanted(w);
        Some(())
    }

    fn gather(&mut self, w: u64, by_register: bool) -> Option<()> {
        let (shape, count) = shape(bits(w, 28, 3))?;
        let (component, mode) = if by_register { (bits(w, 38, 2), bits(w, 36, 2)) } else { (bits(w, 56, 2), bits(w, 54, 2)) };
        if mode > 2 || shape == Shape::Volume {
            return None;
        }
        let mut second = bits(w, 20, 8)..;
        let mut next = |wanted: bool| if wanted { second.next() } else { None };
        let handle = next(by_register);
        let handle = self.handle(w, handle)?;
        let offset = next(mode != 0);
        let last_offset = next(mode == 2);
        let reference = next(bit(w, 50));
        let mut first = bits(w, 8, 8)..;
        let layer = if shape.has_layers() { first.next() } else { None };
        let at: Vec<u32> = first.take(count).collect();
        if let (Some(first), Some(second)) = (offset, last_offset) {
            self.gather_four(handle, shape, component, &at, layer, reference, [first, second]);
        } else {
            self.emit_sample(handle, shape, Action::Gather(component), &at, layer, [None, reference, offset], None);
        }
        self.keep_wanted(w);
        Some(())
    }

    /// Reads single pixels.
    fn fetch(&mut self, w: u64, by_register: bool) -> Option<()> {
        let (shape, count) = shape(bits(w, 28, 3))?;
        if bit(w, 50) || shape.is_cube() {
            return None;
        }
        let mut second = bits(w, 20, 8)..;
        let mut next = |wanted: bool| if wanted { second.next() } else { None };
        let handle = next(by_register);
        let handle = self.handle(w, handle)?;
        let level = next(bit(w, 55));
        let offset = next(bit(w, 35));
        let mut first = bits(w, 8, 8)..;
        let layer = if shape.has_layers() { first.next() } else { None };
        let at: Vec<u32> = first.take(count).collect();
        self.emit_sample(handle, shape, Action::Fetch, &at, layer, [level, None, offset], None);
        self.keep_wanted(w);
        Some(())
    }

    /// Samples with given changes from pixel to pixel.
    fn sloped_sample(&mut self, w: u64, by_register: bool) -> Option<()> {
        let (shape, count) = shape(bits(w, 28, 3))?;
        // A layer and an offset share a register, which is not known here.
        if bit(w, 35) || shape.is_cube() {
            return None;
        }
        let slopes = bits(w, 20, 8) + by_register as u32;
        let handle = self.handle(w, by_register.then_some(bits(w, 20, 8)))?;
        let a = bits(w, 8, 8);
        let at: Vec<u32> = (a..).take(count).collect();
        let layer = shape.has_layers().then_some(a + count as u32);
        self.emit_sample(handle, shape, Action::Slope, &at, layer, [None; 3], Some(slopes));
        self.keep_wanted(w);
        Some(())
    }

    fn texture_size(&mut self, w: u64, by_register: bool) -> Option<()> {
        const SIZE: u32 = 1;
        if bits(w, 22, 6) != SIZE {
            return None;
        }
        let a = bits(w, 8, 8);
        let handle = self.handle(w, by_register.then_some(a))?;
        let level = self.reg(a + by_register as u32);
        // Its shape is known if the program also samples it before.
        let known = self.out.textures.iter().find(|t| t.handle == handle).map(|t| (t.shape, t.sampling));
        let (shape, sampling) = known.unwrap_or((Shape::Flat, Sampling::None));
        let function = self.sample(handle, shape, sampling, Action::Size, false);
        self.emit(format_args!("{{ let t = {function}({level});"));
        self.keep_wanted(w);
        Some(())
    }

    /// Texture sampling in its short form.
    fn short_sample(&mut self, w: u64) -> Option<()> {
        let (a, b) = (bits(w, 8, 8), bits(w, 20, 8));
        use Action::{Auto, Level};
        use Shape::{Cube, Flat, Layers, Volume};
        // Where the place comes from, then the layer, and then the level and what to compare with.
        let (shape, action, at, layer, level, reference) = match bits(w, 53, 4) {
            0 => (Flat, Level, vec![a], None, None, None),
            1 => (Flat, Auto, vec![a, b], None, None, None),
            2 => (Flat, Level, vec![a, b], None, None, None),
            3 => (Flat, Level, vec![a, a + 1], None, Some(b), None),
            4 => (Flat, Auto, vec![a, a + 1], None, None, Some(b)),
            5 => (Flat, Level, vec![a, a + 1], None, Some(b), Some(b + 1)),
            6 => (Flat, Level, vec![a, a + 1], None, None, Some(b)),
            7 => (Layers, Auto, vec![a + 1, b], Some(a), None, None),
            8 => (Layers, Level, vec![a + 1, b], Some(a), None, None),
            9 => (Layers, Level, vec![a + 1, b], Some(a), None, Some(b + 1)),
            10 => (Volume, Auto, vec![a, a + 1, b], None, None, None),
            11 => (Volume, Level, vec![a, a + 1, b], None, None, None),
            12 => (Cube, Auto, vec![a, a + 1, b], None, None, None),
            13 => (Cube, Level, vec![a, a + 1, b], None, Some(b + 1), None),
            _ => return None,
        };
        let handle = self.handle(w, None)?;
        self.emit_sample(handle, shape, action, &at, layer, [level, reference, None], None);
        self.keep_pairs(w, picked(w)?, bit(w, 59));
        Some(())
    }

    fn short_fetch(&mut self, w: u64) -> Option<()> {
        let (a, b) = (bits(w, 8, 8), bits(w, 20, 8));
        use Shape::{Flat, Layers, Volume};
        let (shape, at, layer, level, offset) = match bits(w, 53, 4) {
            0 => (Flat, vec![a], None, None, None),
            1 => (Flat, vec![a], None, Some(b), None),
            2 => (Flat, vec![a, b], None, None, None),
            4 => (Flat, vec![a, a + 1], None, None, Some(b)),
            5 => (Flat, vec![a, a + 1], None, Some(b), None),
            7 => (Volume, vec![a, a + 1, b], None, None, None),
            // Unlike when sampling, the whole place is in the second registers.
            8 => (Layers, vec![b, b + 1], Some(a), None, None),
            12 => (Flat, vec![a, a + 1], None, Some(b), Some(b + 1)),
            _ => return None,
        };
        let handle = self.handle(w, None)?;
        self.emit_sample(handle, shape, Action::Fetch, &at, layer, [level, None, offset], None);
        self.keep_pairs(w, picked(w)?, bit(w, 59));
        Some(())
    }

    fn short_gather(&mut self, w: u64) -> Option<()> {
        let (a, b) = (bits(w, 8, 8), bits(w, 20, 8));
        let (compares, moves) = (bit(w, 50), bit(w, 51));
        let at = if compares || moves { [a, a + 1] } else { [a, b] };
        let offset = moves.then_some(b);
        let reference = compares.then_some(b + moves as u32);
        let handle = self.handle(w, None)?;
        let action = Action::Gather(bits(w, 52, 2));
        self.emit_sample(handle, Shape::Flat, action, &at, None, [None, reference, offset], None);
        self.keep_pairs(w, &[0, 1, 2, 3], !bit(w, 55));
        Some(())
    }

    fn read(&mut self, at: u32) -> Option<String> {
        if self.stage == Stage::Vertex {
            match at {
                INSTANCE_NUMBER => return Some("(u.ids.y + instance)".into()),
                VERTEX_NUMBER => return Some("(u.ids.x + index)".into()),
                _ => {}
            }
        }
        if !self.out.is_first && self.out.between.contains(&at) {
            return Some(format!("m{at}"));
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
            geometry::LAYER => {
                self.set(bits(w, 0, 8), "u.ids.w");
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
            _ => self.place_in_point(at)?,
        };
        if mode == MULTIPLY {
            let by = self.float(bits(w, 20, 8));
            value = format!("({value} * {by})");
        }
        self.set_float(bits(w, 0, 8), &value, bit(w, 51));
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

/// The shape of a texture by its number in instructions, and how many numbers give a place in it.
fn shape(number: u32) -> Option<(Shape, usize)> {
    Some(match number {
        0 => (Shape::Flat, 1),
        1 => (Shape::Layers, 1),
        2 => (Shape::Flat, 2),
        3 => (Shape::Layers, 2),
        4 => (Shape::Volume, 3),
        6 => (Shape::Cube, 3),
        7 => (Shape::CubeLayers, 3),
        _ => return None,
    })
}

/// The components that short instructions keep.
fn picked(w: u64) -> Option<&'static [usize]> {
    let pick = bits(w, 50, 3) as usize;
    if bits(w, 28, 8) as u8 == ZERO {
        Some([&[0][..], &[1], &[2], &[3], &[0, 1], &[0, 3], &[1, 3], &[2, 3]][pick])
    } else {
        [&[0, 1, 2][..], &[0, 1, 3], &[0, 2, 3], &[1, 2, 3], &[0, 1, 2, 3]].get(pick).copied()
    }
}

/// The lower or upper half of a product of 64 bits.
fn product(x: &str, y: &str, high: bool, signed_x: bool, signed_y: bool) -> String {
    if !high {
        return format!("({x} * {y})");
    }
    format!("high_product({x}, {y}, {signed_x}, {signed_y})")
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
    // Not `abs`, which the compiler of DX12 folds into instructions that cannot have it, and then gives up.
    let value = if absolute { format!("bitcast<f32>(bitcast<u32>({value}) & 0x7fffffffu)") } else { value };
    if negative { format!("(-{value})") } else { value }
}

/// A product. Programs can ask for one where zero times anything is zero, even if that is infinite.
fn times(mode: u32, x: &str, y: &str) -> String {
    const ZERO_WINS: u32 = 2;
    if mode == ZERO_WINS { format!("times({x}, {y})") } else { format!("({x} * {y})") }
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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Binding {
    Constants { stage: Stage, buffer: u32, size: u32 },
    /// A texture and, in the next binding, its sampler if it has one, which may be one that compares.
    Texture { shape: Shape, sampler: Option<bool> },
    /// A storage buffer, and whether it may be changed.
    Storage { writes: bool },
    Image { shape: Shape },
}

/// What a program is made for, apart from its shaders.
#[derive(Clone, PartialEq, Eq, Hash, Default, Debug, Serialize, Deserialize)]
pub struct Purpose {
    /// What the textures of both shaders have in them, in order.
    pub textures: Vec<Kind>,
    /// What the targets take. Floats if there is nothing.
    pub targets: Vec<Kind>,
    /// Which pixels to keep, by comparing their alpha with the third number after the scale and offset.
    pub alpha: Option<Compare>,
    /// Formats of the images of all shaders, in order.
    pub images: Vec<Format>,
    /// Attributes that are read from storage buffers, which come after all others.
    pub points: Vec<Point>,
}

/// Another name for every change in how shaders are translated.
pub const TRANSLATOR: &str = env!("RENEGADE_TRANSLATOR");

/// A pair of shaders in one WGSL module, with entry points `vertex` and `fragment`.
///
/// Binding 0 has, as vectors of 4: scale and offset from clip space to the host's, and then the component sources
/// of each texture in the order of the bindings.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Program {
    pub wgsl: String,
    pub bindings: Vec<Binding>,
    /// Vertex attributes that are used. All of them are vectors of 4 words, at the location with their number.
    pub attributes: Vec<u32>,
    /// How many colors come out.
    pub colors: usize,
    /// What it was made from, unless it is one of Renegade's own.
    #[serde(skip)]
    pub origin: Option<std::sync::Arc<Origin>>,
}

const HELPERS: &str = "
fn sources_of_numbers(t: vec4u, s: vec4u) -> vec4u {
    var all = array<u32, 8>(0u, 0u, t.x, t.y, t.z, t.w, 1u, 1u);
    return vec4u(all[s.x & 7u], all[s.y], all[s.z], all[s.w]);
}
// A sum and whether it was too large.
fn sum(x: u32, y: u32, one: u32) -> vec2u {
    let a = x + y;
    let b = a + one;
    return vec2u(b, u32(a < x) | u32(b < a));
}
fn high_product(x: u32, y: u32, signed_x: bool, signed_y: bool) -> u32 {
    let low = (x & 0xffffu) * (y & 0xffffu);
    let a = (x >> 16u) * (y & 0xffffu) + (low >> 16u);
    let b = (x & 0xffffu) * (y >> 16u) + (a & 0xffffu);
    let high = (x >> 16u) * (y >> 16u) + (a >> 16u) + (b >> 16u);
    return high - select(0u, y, signed_x && x >> 31u != 0u) - select(0u, x, signed_y && y >> 31u != 0u);
}
fn shifted(low: u32, high: u32, by: u32) -> u32 {
    let n = min(by, 63u);
    if (n == 0u) { return low; }
    if (n >= 32u) { return high >> (n - 32u); }
    return low >> n | high << (32u - n);
}
fn shifted_left(low: u32, high: u32, by: u32) -> u32 {
    let n = min(by, 63u);
    if (n == 0u) { return high; }
    if (n >= 32u) { return low << (n - 32u); }
    return high << n | low >> (32u - n);
}
// Where in a pixel of the program this one is. The middle, unless there are more pixels than it knows of.
var<private> inner: vec3f = vec3f(0.5);
// How many times larger a texture is here than the program thinks, which the renderer adds to what is known about it.
fn larger(z: vec4u) -> f32 { let n = z.x >> 4u & 0xfffu; return select(f32(n) / 256.0, 1.0, n == 0u); }
fn times(x: f32, y: f32) -> f32 { return select(x * y, 0.0, x == 0.0 || y == 0.0); }
fn sources(t: vec4f, s: vec4u) -> vec4f {
    var all = array<f32, 8>(0.0, 0.0, t.x, t.y, t.z, t.w, 1.0, 1.0);
    return vec4f(all[s.x & 7u], all[s.y], all[s.z], all[s.w]);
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
            writeln!(out, "var none = false; var negative = false; var carry = false;").unwrap();
        }
        if self.local != 0 {
            writeln!(out, "var local: array<u32, {}>;", self.local).unwrap();
        }
        self.predicates.iter().for_each(|p| writeln!(out, "var p{p} = false;").unwrap());
    }
}

/// The function for one way of using a texture. `p` is the letter of the stage, and `z` where components come from is.
fn sample_function(p: char, index: usize, sample: &Sample, texture: &Texture, kind: Kind, is_fragment: bool) -> String {
    let i = sample.texture;
    let (t, s) = (format!("{p}t{i}"), format!("{p}s{i}"));
    let shape = texture.shape;
    let name = format!("{p}sample{index}");
    let is_deep = shape.is_cube() || shape == Shape::Volume;
    let (part, vector) = if is_deep { ("", "vec3") } else { (".xy", "vec2") };
    let layer = if shape.has_layers() { ", i32(layer)" } else { "" };
    // From what the host gives to what registers hold.
    let to_bits = |value: &str| match kind {
        Kind::Float => format!("return bitcast<vec4u>(sources({value}, z));"),
        Kind::Depth => format!("return bitcast<vec4u>(sources(vec4f({value}, 0.0, 0.0, 1.0), z));"),
        Kind::Sint => format!("return sources_of_numbers(bitcast<vec4u>({value}), z);"),
        Kind::Uint => format!("return sources_of_numbers({value}, z);"),
    };
    let mut w = String::new();
    match sample.action {
        Action::Size => {
            writeln!(w, "fn {name}(level: u32) -> vec4u {{").unwrap();
            let levels = format!("textureNumLevels({t})");
            writeln!(w, "let real = textureDimensions({t}, min(level, {levels} - 1u));").unwrap();
            let number = if shape == Shape::Volume { "vec3" } else { "vec2" };
            writeln!(w, "let size = {number}u(round({number}f(real) / larger(u.{p}z{i})));").unwrap();
            let third = match shape {
                Shape::Volume => "size.z".into(),
                shape if shape.has_layers() => format!("textureNumLayers({t})"),
                _ => "1u".into(),
            };
            writeln!(w, "return vec4u(size.xy, {third}, {levels});\n}}").unwrap();
            return w;
        }
        Action::Fetch => {
            writeln!(w, "fn {name}(at: vec3i, layer: u32, level: i32, offset: vec3i) -> vec4u {{").unwrap();
            writeln!(w, "let z = u.{p}z{i}; let real = vec3i(vec3u(textureDimensions({t}, level){}));", if is_deep { "" } else { ", 1u" })
                .unwrap();
            writeln!(w, "let size = vec3i(round(vec3f(real) / larger(z)));").unwrap();
            writeln!(w, "var place = at + offset;").unwrap();
            if !is_deep {
                // Long lines of pixels go on in the next one.
                writeln!(w, "if (at.y == 0 && place.x >= size.x) {{ place = vec3i(place.x % size.x, place.x / size.x, 0); }}").unwrap();
            }
            if !is_deep {
                // A pixel that is several here: the one of them that is where the program draws in its own pixel.
                writeln!(w, "if (larger(z) != 1.0) {{ place = vec3i(floor((vec3f(place) + inner) * larger(z))); }}").unwrap();
            }
            writeln!(w, "{}\n}}", to_bits(&format!("textureLoad({t}, place{part}{layer}, level)"))).unwrap();
            return w;
        }
        _ => {}
    }
    writeln!(
        w,
        "fn {name}(at: vec3f, layer: u32, level: f32, reference: f32, offset: vec3i, dx: vec3f, dy: vec3f) -> vec4u {{"
    )
    .unwrap();
    writeln!(w, "let z = u.{p}z{i}; var place = at{part}; let bias = f32(bitcast<i32>(z.x) >> 16u) / 256.0;").unwrap();
    if !shape.is_cube() {
        let level = if sample.action == Action::Level { ", u32(max(level, 0.0))" } else { "" };
        writeln!(w, "let real = {vector}f(textureDimensions({t}{level})); let size = real / larger(z);").unwrap();
        // Places that are counted in pixels.
        writeln!(w, "if ((z.x & 8u) != 0u) {{ place = place / ({vector}f(textureDimensions({t})) / larger(z)); }}").unwrap();
        if sample.has_offset {
            writeln!(w, "place = place + {vector}f(offset{part}) / size;").unwrap();
        }
    }
    let compares = texture.sampling == Sampling::Compare;
    let nearest = |level: &str| {
        let place = format!("{vector}i(clamp(floor(place * real), {vector}f(0.0), real - 1.0))");
        format!("textureLoad({t}, {place}{layer}, {level})")
    };
    let call = format!("{t}, {s}, place{layer}");
    let auto = sample.action == Action::Auto && is_fragment;
    let body = match (kind, sample.action) {
        (Kind::Sint | Kind::Uint, _) if shape.is_cube() => "return vec4u();".into(),
        (Kind::Sint | Kind::Uint, _) => to_bits(&nearest("0")),
        (Kind::Depth, Action::Gather(_)) if compares => format!("return bitcast<vec4u>(textureGatherCompare({call}, reference));"),
        (Kind::Depth, _) if compares && auto => format!("return vec4u(bitcast<u32>(textureSampleCompare({call}, reference)));"),
        (Kind::Depth, _) if compares => format!("return vec4u(bitcast<u32>(textureSampleCompareLevel({call}, reference)));"),
        // Depths that are not in a depth buffer cannot be compared by the host.
        _ if compares && shape.is_cube() => "return vec4u(0x3f800000u);".into(),
        _ if compares => format!("return vec4u(select(0u, 0x3f800000u, reference <= {}.x));", nearest("0")),
        (Kind::Depth, Action::Gather(_)) => format!("return bitcast<vec4u>(textureGather({call}));"),
        (Kind::Depth, Action::Level) => to_bits(&format!("textureSampleLevel({call}, i32(level))")),
        (Kind::Depth, _) if is_fragment => to_bits(&format!("textureSample({call})")),
        (Kind::Depth, _) => to_bits(&format!("textureSampleLevel({call}, 0)")),
        (_, Action::Gather(component)) => {
            // Which one it is depends on where components come from, and the host has to know it before.
            let mut body = format!("switch z[{component}] & 7u {{\n");
            for c in 0..4 {
                writeln!(body, "case {}u: {{ return bitcast<vec4u>(textureGather({c}, {call})); }}", c + 2).unwrap();
            }
            body + "case 0u, 1u: { return vec4u(); }\ndefault: { return vec4u(0x3f800000u); }\n}"
        }
        (_, Action::Bias) => to_bits(&format!("textureSampleBias({call}, level + bias)")),
        (_, Action::Slope) => to_bits(&format!("textureSampleGrad({call}, dx{part} * exp2(bias), dy{part} * exp2(bias))")),
        (_, Action::Auto) if auto => to_bits(&format!("textureSampleBias({call}, bias)")),
        _ => to_bits(&format!("textureSampleLevel({call}, level + bias)")),
    };
    writeln!(w, "{body}\n}}").unwrap();
    w
}

/// Whether the functions for a texture use its sampler.
fn has_sampler(texture: &Texture, kind: Kind) -> bool {
    match (texture.sampling, kind) {
        (Sampling::None, _) | (_, Kind::Sint | Kind::Uint) => false,
        (Sampling::Compare, Kind::Float) => false,
        _ => true,
    }
}

/// The numbers of the vectors that attributes are in.
fn vectors(offsets: &BTreeSet<u32>) -> BTreeSet<u32> {
    offsets.iter().map(|o| (o - GENERIC) / 16).collect()
}

/// What all stages of a program need from outside, and the start of its text.
struct Declared {
    wgsl: String,
    bindings: Vec<Binding>,
    /// The first number that no binding has.
    next: usize,
}

/// Declares the bindings of some stages, each with the letter that its names start with.
fn declare(stages: &[(Stage, &Shader, char)], purpose: &Purpose) -> Declared {
    let mut w = String::new();
    let mut bindings = Vec::new();
    let mut setup = String::from("struct Setup { scale: vec4f, offset: vec4f, ids: vec4u,\n");
    // After everything about textures.
    let mut places = String::new();
    let mut globals = String::new();
    let mut functions = String::new();
    let mut kinds = purpose.textures.iter();
    let mut formats = purpose.images.iter();
    // Buffers cannot be changed in one place and only read in another at the same time.
    let writes = stages.iter().any(|s| s.1.global.writes());
    let mut at = 1;
    // They are in a group of their own, as many draws use the same ones.
    let mut samplers = 0;
    for &(stage, shader, p) in stages {
        // The host leaves out bindings that nothing uses, and then no longer takes what is bound there.
        let mut keep = String::from("_ = u.ids.x;\n");
        for (&buffer, &size) in &shader.constants {
            let size = size.next_multiple_of(16);
            let count = size / 16;
            writeln!(globals, "@group(0) @binding({at}) var<uniform> {p}c{buffer}: array<vec4u, {count}>;").unwrap();
            bindings.push(Binding::Constants { stage, buffer, size });
            writeln!(keep, "_ = {p}c{buffer}[0].x;").unwrap();
            at += 1;
        }
        let mut own = Vec::new();
        for (i, texture) in shader.textures.iter().enumerate() {
            let kind = kinds.next().copied().unwrap_or(Kind::Float);
            own.push(kind);
            writeln!(setup, "{p}z{i}: vec4u,").unwrap();
            let dimension = match texture.shape {
                Shape::Flat => "2d",
                Shape::Layers => "2d_array",
                Shape::Cube => "cube",
                Shape::CubeLayers => "cube_array",
                Shape::Volume => "3d",
            };
            let host = match kind {
                Kind::Float => format!("texture_{dimension}<f32>"),
                Kind::Sint => format!("texture_{dimension}<i32>"),
                Kind::Uint => format!("texture_{dimension}<u32>"),
                Kind::Depth => format!("texture_depth_{dimension}"),
            };
            writeln!(globals, "@group(0) @binding({at}) var {p}t{i}: {host};").unwrap();
            at += 1;
            let sampler = has_sampler(texture, kind).then_some(texture.sampling == Sampling::Compare);
            if let Some(compares) = sampler {
                let host = if compares { "sampler_comparison" } else { "sampler" };
                writeln!(globals, "@group(1) @binding({samplers}) var {p}s{i}: {host};").unwrap();
                samplers += 1;
            }
            bindings.push(Binding::Texture { shape: texture.shape, sampler });
            writeln!(keep, "_ = textureDimensions({p}t{i});").unwrap();
        }
        for (i, sample) in shader.samples.iter().enumerate() {
            let texture = &shader.textures[sample.texture];
            functions += &sample_function(p, i, sample, texture, own[sample.texture], stage == Stage::Fragment);
        }
        let mut regions = Vec::new();
        for i in 0..shader.regions().len() {
            let (access, word) = (if writes { "read_write" } else { "read" }, shader.global.word());
            writeln!(places, "{p}b{i}: vec4u,").unwrap();
            writeln!(globals, "@group(0) @binding({at}) var<storage, {access}> {p}g{i}: array<{word}>;").unwrap();
            let (start, size) = (format!("u.{p}b{i}.x"), format!("u.{p}b{i}.y"));
            regions.push(memory::Region { words: format!("{p}g{i}"), start, size });
            bindings.push(Binding::Storage { writes });
            writeln!(keep, "_ = arrayLength(&{p}g{i});").unwrap();
            at += 1;
        }
        if shader.global.is_used() {
            let starts = shader.regions();
            functions += &memory::functions(&format!("{p}global"), &regions, &shader.global);
            for (start, accesses) in &shader.rooted {
                let with_atomics = !shader.global.atomics.is_empty();
                let accesses = memory::Accesses { with_atomics, ..accesses.clone() };
                // Those that turn out not to be the start of a buffer look everywhere.
                let own = starts.iter().position(|s| s == start).map_or(&regions[..], |i| &regions[i..i + 1]);
                functions += &memory::functions(&memory::rooted(&format!("{p}global"), *start), own, &accesses);
            }
        }
        for (i, image) in shader.images.iter().enumerate() {
            let format = formats.next().copied().unwrap_or(Format::Rgba8);
            let (variable, own) = images::declare(p, i, image, format, at);
            globals += &variable;
            functions += &own;
            bindings.push(Binding::Image { shape: image.shape });
            writeln!(keep, "_ = textureDimensions({p}i{i});").unwrap();
            at += 1;
        }
        write!(functions, "fn {p}keep() {{\n{keep}}}\n").unwrap();
    }
    for point in &purpose.points {
        let i = point.attribute;
        writeln!(places, "a{i}b: vec4u,").unwrap();
        writeln!(globals, "@group(0) @binding({at}) var<storage, read> a{i}g: array<u32>;").unwrap();
        functions += &point.function();
        bindings.push(Binding::Storage { writes: false });
        at += 1;
    }
    if stages.iter().any(|s| s.1.doubles) {
        functions.insert_str(0, doubles::FUNCTIONS);
    }
    write!(w, "{setup}{places}}}\n@group(0) @binding(0) var<uniform> u: Setup;\n{globals}{HELPERS}{functions}").unwrap();
    Declared { wgsl: w, bindings, next: at }
}

/// The stages of a program between vertices and pixels.
#[derive(Clone, Copy)]
pub enum Between<'a> {
    Nothing,
    /// For primitives with some number of corners.
    Geometry(&'a Shader, u32),
    Tessellation(Tessellation<'a>),
}

pub fn link(vertex: &Shader, fragment: &Shader, purpose: &Purpose) -> Program {
    link_all(vertex, Between::Nothing, fragment, purpose)
}

/// The same with more stages. One more storage buffer comes last if there are any.
pub fn link_all(vertex: &Shader, between: Between, fragment: &Shader, purpose: &Purpose) -> Program {
    let mut stages = vec![(Stage::Vertex, vertex, 'v')];
    match between {
        Between::Nothing => {}
        Between::Geometry(geometry, _) => stages.push((Stage::Geometry, geometry, 'g')),
        Between::Tessellation(t) => {
            stages.extend(t.control.map(|c| (Stage::Control, c, 'h')));
            stages.push((Stage::Evaluation, t.evaluation, 'e'));
        }
    }
    stages.push((Stage::Fragment, fragment, 'f'));
    let declared = declare(&stages, purpose);
    let (mut w, mut bindings) = (declared.wgsl, declared.bindings);

    let passed = vectors(&fragment.reads);
    // The same corner in another program has to be at exactly the same place, or surfaces would shine through each other.
    writeln!(w, "struct Passed {{\n@builtin(position) @invariant position: vec4f,").unwrap();
    for (location, i) in passed.iter().enumerate() {
        let how = match i {
            i if fragment.flat.contains(i) => "@interpolate(flat) ",
            i if fragment.linear.contains(i) => "@interpolate(linear) ",
            _ => "",
        };
        writeln!(w, "@location({location}) {how}in{i}: vec4f,").unwrap();
    }
    writeln!(w, "}}").unwrap();

    let mut attributes = points::others(attributes(vertex), &purpose.points);
    w += &match between {
        Between::Nothing => vertex_stage(vertex, &passed, &attributes, &purpose.points),
        Between::Geometry(geometry, corners) => geometry::stage(vertex, geometry, &passed, corners, declared.next),
        Between::Tessellation(t) => tessellation::stage(vertex, &t, &passed, declared.next),
    };
    if !matches!(between, Between::Nothing) {
        bindings.push(Binding::Storage { writes: false });
        attributes.clear();
    }

    let colors = fragment.color_registers().map(|(target, _)| target as usize + 1).max().unwrap_or(0);
    writeln!(w, "struct Results {{").unwrap();
    let kind_of = |target: usize| purpose.targets.get(target).copied().unwrap_or(Kind::Float);
    for i in 0..colors {
        let host = match kind_of(i) {
            Kind::Uint => "vec4u",
            Kind::Sint => "vec4i",
            _ => "vec4f",
        };
        writeln!(w, "@location({i}) color{i}: {host},").unwrap();
    }
    if fragment.writes_depth || colors == 0 {
        writeln!(w, "@builtin(frag_depth) depth: f32,").unwrap();
    }
    writeln!(w, "}}\n@fragment fn fragment(passed: Passed, @builtin(front_facing) facing: bool) -> Results {{").unwrap();
    writeln!(w, "let position = vec4f(passed.position.xy / u.scale.w, passed.position.zw);").unwrap();
    if fragment.samples.iter().any(|s| s.action == Action::Fetch) {
        w += "inner = vec3f(fract(position.xy), 0.5);\n";
    }
    passed.iter().for_each(|i| writeln!(w, "let in{i} = passed.in{i};").unwrap());
    w += "fkeep();\n";
    fragment.locals(&mut w);
    let mut exit = String::from("{ var q: Results;\n");
    let mut next = 0;
    for (target, component) in fragment.color_registers() {
        let value = match kind_of(target as usize) {
            Kind::Uint => format!("r{next}"),
            Kind::Sint => format!("bitcast<i32>(r{next})"),
            _ => format!("bitcast<f32>(r{next})"),
        };
        writeln!(exit, "q.color{target}[{component}] = {value};").unwrap();
        if let (0, 3, Some(test), Kind::Float) = (target, component, purpose.alpha, kind_of(0)) {
            let sign = match test {
                Compare::Never => "false && 0.0 ==",
                Compare::Less => "q.color0.w <",
                Compare::Equal => "q.color0.w ==",
                Compare::LessEqual => "q.color0.w <=",
                Compare::Greater => "q.color0.w >",
                Compare::NotEqual => "q.color0.w !=",
                Compare::GreaterEqual => "q.color0.w >=",
                Compare::Always => "true || 0.0 ==",
            };
            writeln!(exit, "if (!({sign} bitcast<f32>(u.ids.z))) {{ discard; }}").unwrap();
        }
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
    Program { wgsl: w, bindings, attributes, colors, origin: None }
}

/// The vertex stage of a program without a geometry stage.
fn vertex_stage(vertex: &Shader, passed: &BTreeSet<u32>, attributes: &[u32], points: &[Point]) -> String {
    let mut w = String::new();
    let numbered = ["@builtin(vertex_index) index: u32", "@builtin(instance_index) instance: u32"].map(String::from).into_iter();
    let inputs: Vec<_> = numbered.chain(attributes.iter().map(|i| format!("@location({i}) in{i}: vec4u"))).collect();
    writeln!(w, "@vertex fn vertex({}) -> Passed {{", inputs.join(", ")).unwrap();
    w += "vkeep();\n";
    w += &points::read(points);
    vertex.locals(&mut w);
    geometry::outputs(&mut w, vertex, passed.iter().flat_map(|i| (0..4).map(move |c| GENERIC + i * 16 + c * 4)));
    let exit = format!("{{ {}return q; }}", geometry::hand_over(passed, vertex.writes_layer()));
    w += &vertex.body.replace(EXIT, &exit);
    w += "}\n";
    w
}
