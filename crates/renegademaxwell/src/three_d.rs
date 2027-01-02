// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d.rs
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

//! The 3D engine: reads its registers and guest memory, and tells the renderer what to draw.

use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use rustc_hash::FxHashMap as HashMap;

use crate::buffer::Buffer;
use crate::etc2;
use crate::render::{numbers as numbers_of, *};
use crate::shader::{self, Binding, Handle, Program, Purpose, Shader, Stage};
use crate::tiling::Layout;
use crate::{address, Host, Registers, Watch};
use code::Code;

mod again;
mod code;
mod compute;
mod constants;
mod counted;
mod geometry;
mod later;
mod merge;
mod meshes;
mod origins;
mod mixed;
mod patched;
pub mod repeat;
mod begun;
mod packed;
mod spread;
mod sprites;
mod rows;
mod shared;
mod slots;
mod sieve;
mod stages;
mod feedback;
pub use feedback::is_report as is_feedback_report;
mod past;
mod points;
mod quiet;
mod left_out;
mod looked;
mod ranges;
mod recorded;
mod storage;
mod streams;
mod surfaces;
mod vertices;
mod wanted;
mod windows;
mod worth;

/// The last one is for compute jobs.
const STAGES: usize = 6;
const CONSTANT_BUFFERS: usize = 18;
const MOST_VERTICES: u32 = 1 << 22;

struct Compiled {
    code: Code,
    /// With a number of its own. `None` if it cannot be translated.
    shader: Option<(usize, Rc<Shader>)>,
}

pub use past::Past;

#[derive(Default)]
pub struct ThreeD {
    /// Address and size of the constant buffers of each stage.
    constants: [[(u64, u32); CONSTANT_BUFFERS]; STAGES],
    /// Programs by address and stage.
    shaders: HashMap<(u64, Stage), Compiled>,
    /// Vertex programs of two parts, by the addresses of both.
    doubles: HashMap<[u64; 2], stages::Double>,
    /// How many shaders were translated.
    translated: usize,
    /// By the numbers of the vertex and fragment shaders and those between them, the corners of what goes into these, and
    /// what they make of patches.
    programs: HashMap<([usize; 4], u32, Option<shader::Grid>, Purpose), Arc<Program>>,
    compute_programs: HashMap<(usize, Purpose, shader::Group), Arc<Program>>,
    origins: origins::Origins,
    storage: storage::Buffers,
    meshes: meshes::Meshes,
    inputs: recorded::Inputs,
    kept_constants: constants::Constants,
    slots: slots::Slots,
    streams: streams::Streams,
    surfaces: surfaces::Surfaces,
    begun: begun::Begun,
    feedback: feedback::Feedback,
    /// The list when textures were last looked at and the writes of the GPU until then, the hash of what they held, and what
    /// tells of writes since then.
    textures: HashMap<TextureKey, ((u64, u64), u64, Option<Watch>)>,
    /// Goes up with each list of commands. The program does not change what one needs while the GPU is at it.
    pub list: u64,
    /// Which instance of a draw this is.
    instance: u32,
    repeating: Option<repeat::Repeating>,
    sprites: sprites::Sprites,
    counted: counted::Counted,
    looked: looked::Looked,
    left_out: left_out::LeftOut,
    reported: HashSet<String>,
    pub counters: crate::counters::Counters,
}

fn float(r: &Registers, at: usize) -> f32 {
    f32::from_bits(r[at])
}

/// Low and high half.
fn halves(v: u32) -> (u32, u32) {
    (v & 0xffff, v >> 16)
}

impl ThreeD {
    fn report(&mut self, what: String) {
        if !self.reported.contains(&what) {
            renegadelog::warn!(Gpu, "Cannot draw something: {what}");
            self.reported.insert(what);
        }
    }

    /// Starts a draw, which is another instance of the last one or has nothing to do with it.
    pub fn begin(&mut self, value: u32) {
        let (next, same) = (value >> 26 & 1 != 0, value >> 27 & 1 != 0);
        self.instance = match (next, same) {
            (true, _) => self.instance.wrapping_add(1),
            (_, true) => self.instance,
            _ => 0,
        };
    }

    /// Binds a constant buffer to a stage.
    pub fn bind_constants(&mut self, r: &Registers, stage: usize, value: u32) {
        let index = (value >> 4 & 0x1f) as usize;
        if let Some(slot) = self.constants.get_mut(stage).and_then(|s| s.get_mut(index)) {
            *slot = if value & 1 != 0 { (address(r, 0x8e1), r[0x8e0] & 0x1_ffff) } else { (0, 0) };
        }
    }

    pub fn clear(&mut self, r: &Registers, host: &mut dyn Host, value: u32) {
        if self.left_out.leaves_out(r, host) {
            return;
        }
        let index = (value >> 6 & 15) as usize;
        let mask = value >> 2 & 15;
        // Without color this is still what the depth buffer is used with.
        let layer = value >> 10 & 0x7ff;
        let target = match target(r, host, index, layer) {
            Ok(target) => target,
            Err(what) => return self.report(what),
        };
        let both = depth_buffer(r, host, layer);
        let has = depth_parts(r);
        let depth = both.filter(|_| value & 1 != 0 && has.0);
        let stencil = both.filter(|_| value & 2 != 0 && has.1);
        let size = match (&target, &depth.or(stencil)) {
            _ if mask == 0 && depth.is_none() && stencil.is_none() => return,
            (Some(t), _) => [t.width, t.height],
            (None, Some((_, size))) => *size,
            _ => return,
        };
        let mut area = [0, 0, size[0], size[1]];
        // Clears can keep to the scissor.
        if r[0x43e] >> 8 & 1 != 0 {
            area = intersect(area, scissor(r));
        }
        let clear = Clear {
            target,
            color: std::array::from_fn(|i| float(r, 0x360 + i)),
            mask,
            depth: depth.map(|(at, size)| (at, size, float(r, 0x364))),
            stencil: stencil.map(|(at, size)| (at, size, r[0x368] as u8)),
            area,
        };
        if area[2] == 0 || area[3] == 0 {
            return;
        }
        match target {
            Some(target) if mask == 15 && area == [0, 0, size[0], size[1]] => self.start_empty(target),
            Some(target) => self.start(r, host, index, layer, target),
            None => {}
        }
        if let Some(renderer) = host.renderer() {
            renderer.clear(clear);
        }
    }

    pub fn draw(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool) {
        if host.renderer().is_none() {
            return;
        }
        self.settle_for_draw(r, host, indexed);
        if !crate::counters::is_wanted(r, host) {
            return;
        }
        self.counters.add(r, if indexed { r[0x5f8] } else { r[0x35e] });
        if !feedback::is_on(r) && self.left_out.leaves_out(r, host) {
            return;
        }
        if self.repeat(r, host, indexed) {
            return;
        }
        if !feedback::is_on(r) {
            self.ask_early(host);
        }
        self.release(host);
        if let Err(what) = self.try_draw(r, host, indexed) {
            self.report(what);
        }
    }

    fn try_draw(&mut self, r: &Registers, host: &mut dyn Host, indexed: bool) -> Result<(), String> {
        // Which target each output of the shader goes to.
        let order: Vec<usize> = (0..(r[0x487] & 15).min(8)).map(|i| (r[0x487] >> (4 + i * 3) & 7) as usize).collect();
        if r[if indexed { 0x5f8 } else { 0x35e }] == 0 {
            return Ok(());
        }
        let restart = (r[0x591] & 1 != 0 && indexed).then_some(r[0x592]);
        let has_grid = r[0x830] & 1 != 0;
        // Whether there are stages between vertices and pixels.
        let sprite = self.sprite(r, host)?;
        let has_middle = has_grid || r[0x840] & 1 != 0 || sprite.is_some();
        let (mut topology, mut corners) = (Topology::Triangles, 0);
        let known = if has_middle { None } else { Some(self.list(r, host, indexed)?) };
        let mut vertices = match known {
            Some(_) => Vec::new(),
            None if indexed => indices(r, host)?,
            None => (r[0x35d]..r[0x35d] + r[0x35e]).collect(),
        };
        let list = if let Some(known) = &known {
            topology = known.topology;
            Vec::new()
        } else if has_grid {
            let (count, list) = stages::patches(r, &vertices, restart)?;
            corners = count;
            list
        } else if has_middle {
            let (count, list) = geometry::assemble_for(r[0x586] & 0xffff, &vertices, restart)?;
            corners = count;
            list
        } else {
            let (kind, list) = assemble(r[0x586] & 0xffff, &vertices, restart)?;
            topology = kind;
            list
        };
        vertices.clear();
        if known.as_ref().map_or(list.is_empty(), |k| k.indices.is_empty()) {
            return Ok(());
        }

        if (has_middle || feedback::is_on(r)) && self.counted.cannot() {
            return Ok(());
        }
        let vertex = self.vertex_shader(r, host)?;
        let fragment = self.shader(r, host, Stage::Fragment, 0x850)?;
        let is_sprite = sprite.is_some();
        let middle = match sprite {
            Some(sprite) => stages::Middle::Geometry(sprite),
            None => self.middle(r, host)?,
        };
        let middle_stages = middle.stages();
        let mut stages = Vec::with_capacity(2 + middle_stages.len());
        stages.push((Stage::Vertex, &*vertex.1));
        stages.extend(middle_stages);
        stages.push((Stage::Fragment, &*fragment.1));
        self.settle_constants(r, host, &stages);
        if feedback::is_on(r) {
            match &known {
                Some(list) => self.record(r, host, &vertex, list, indexed)?,
                None => self.report("points recorded after a geometry program".into()),
            }
            if !feedback::draws(r) {
                return Ok(());
            }
        }
        // Without a target there can still be something that shaders write to.
        let writes = stages.iter().any(|(_, s)| !s.images.is_empty() || s.uses_storage().1);
        if writes {
            self.left_out.keep(r);
        }
        let [x, y, w, h] = viewport_area(r);
        let fallback = (writes && w != 0 && h != 0).then(|| [(x + w).min(8192), (y + h).min(8192)]);
        // The last stage before pixels chooses the layer.
        let layers = if stages[stages.len() - 2].1.writes_layer() { spread::layers(r, &order) } else { 1 };
        let mut steps = self.steps(r, host, &order, layers, fallback)?;
        let clip = scissor(r);
        let area_of = |size: [u32; 2]| intersect(intersect([0, 0, size[0], size[1]], clip), [x, y, w, h]);
        steps.retain(|s| area_of(s.size)[2..].iter().all(|&side| side != 0));
        if steps.is_empty() {
            return Ok(());
        }
        for step in &steps {
            for (&index, target) in order.iter().zip(&step.targets) {
                if let Some(target) = target {
                    self.start(r, host, index, step.layer, *target);
                }
            }
        }
        let kinds: Vec<Option<Format>> = (0..steps[0].targets.len())
            .map(|i| steps.iter().find_map(|s| s.targets[i]).map(|t| t.format))
            .collect();
        let mut found = Vec::with_capacity(stages.iter().map(|(_, shader)| shader.textures.len()).sum());
        let mut images = Vec::new();
        for &(stage, shader) in &stages {
            for texture in &shader.textures {
                let handle = self.handle(r, host, stage, texture.handle);
                found.push(self.texture(r, host, handle, texture.shape)?);
            }
            images.extend(self.images(r, host, stage, shader)?);
        }
        // Vertices are renumbered from the first one that is used.
        let (first, last) = match &known {
            Some(known) => (known.first, known.last),
            None => (list.iter().copied().min().unwrap_or(0), list.iter().copied().max().unwrap_or(0)),
        };
        if last - first >= MOST_VERTICES {
            return Err("too many vertices".into());
        }
        let mut indices: Vec<u32> = list.iter().map(|i| i - first).collect();
        let base = if indexed { r[0x50d] } else { 0 };
        let numbers = first.wrapping_add(base)..last.wrapping_add(base).wrapping_add(1);
        // Those that a shader wrote stay where they are, unless something else needs them.
        let points = if middle.is_none() && !writes {
            self.points(r, host, vertex.1.known_attributes(), &numbers, true)
        } else {
            self.settle_streams(r, host, vertex.1.known_attributes());
            points::Points::default()
        };
        let purpose = Purpose {
            textures: found.iter().map(|f| f.kind).collect(),
            targets: kinds.iter().map(|f| f.map_or(Kind::Float, Format::kind)).collect(),
            alpha: if r[0x4bb] & 1 != 0 { Some(comparison(r[0x4c5])?) } else { None },
            images: images.iter().map(|i: &TextureKey| i.format).collect(),
            points: points.all.clone(),
        };
        let ([one, two], grid) = middle.numbers();
        let program = self.programs.entry(([vertex.0, one, two, fragment.0], corners, grid, purpose));
        let link = |key: &(_, _, _, Purpose)| {
            let program = shader::link_all(&vertex.1, middle.for_link(corners), &fragment.1, &key.3);
            let codes = self.origins.of(&[&[(Stage::Vertex, vertex.0)][..], &middle.shaders(), &[(Stage::Fragment, fragment.0)]].concat());
            origins::known(program, shader::Origin::draw(codes, corners, grid, key.3.clone()))
        };
        let program = program.or_insert_with_key(link).clone();

        let instance = [self.instance, r[0x50e]];
        // The first instance is only for attributes. Programs that want it in this number add it themselves.
        let ids = [numbers.start, self.instance];
        let attributes = points.others(vertex.1.known_attributes());
        let is_instanced = |&attribute: &u32| {
            let a = r[0x458 + attribute as usize];
            a >> 6 & 1 == 0 && r[0x620 + (a & 0x1f) as usize] & 1 != 0
        };
        let (once, each): (Vec<u32>, Vec<u32>) = attributes.iter().partition(|a| middle.is_none() && is_instanced(a));
        // Nobody knows how many rows it would take.
        if !once.is_empty() && self.counted.cannot() {
            return Ok(());
        }
        let instanced = (0..).zip(&program.attributes).filter(|(_, a)| once.contains(a)).map(|(i, _)| 1 << i).sum();
        let kept = if known.is_some() { Some(self.vertices(r, host, &each, numbers.clone(), instance)?) } else { None };
        let mut vertices = if kept.is_none() { fetch(r, host, &each, numbers, instance)? } else { Vec::new() };
        let rows = rows::row(r, host, &once, instance)?;

        let mut own = setup(r, steps[0].size, ids, steps[0].layer);
        let constants = self.constants_for(host, &program);
        // Where the components of each texture come from is part of the first buffer.
        for source in found.iter().flat_map(|f| f.sources) {
            own.extend_from_slice(&source.to_le_bytes());
        }
        let textures: Vec<_> = found.iter().map(|f| (f.key, f.sampler)).collect();
        let mut storage = self.storage(host, &stages, &mut own);
        points.add(&mut storage, &mut own);
        if let stages::Middle::Tessellation { control, grid, .. } = &middle {
            let (buffer, points) = stages::grids(r, *grid, control.is_some(), corners, &indices, &vertices, self.instance);
            storage.push(buffer);
            (topology, indices) = (grid.topology, points);
            vertices.clear();
        }
        let description = if let stages::Middle::Geometry(g) = &middle { g.1.geometry } else { None };
        if let Some(description) = description {
            if is_sprite {
                indices.extend(sprites::words(r));
            }
            storage.push(geometry::pulled(&indices, &vertices, self.instance));
            topology = description.topology;
            indices = (0..list.len() as u32 / corners * description.vertices()).collect();
            vertices.clear();
            if indices.is_empty() {
                return Ok(());
            }
        }

        let color = |&index: &usize| {
            let mask = r[0x680 + if r[0x3e4] & 1 != 0 { 0 } else { index }];
            let mask = (0..4).map(|i| (mask >> (i * 4) & 1) << i).sum();
            Ok(ColorState { blend: blend(r, index)?, mask })
        };
        let mut state = State {
            topology,
            colors: match order.is_empty() || kinds[0].is_some() && steps[0].targets[0] == Some(spread::nowhere(steps[0].size)) {
                true => vec![ColorState { blend: None, mask: 0 }; kinds.len()],
                false => order.iter().map(color).collect::<Result<_, String>>()?,
            },
            cull: match (r[0x646] & 1, r[0x648]) {
                // Points have no sides.
                _ if is_sprite => None,
                (0, _) => None,
                (_, 0x404) => Some(Cull::Front),
                (_, 0x405) => Some(Cull::Back),
                _ => return Ok(()),
            },
            // Surfaces that start at the bottom turn triangles around.
            front_is_clockwise: (r[0x647] == 0x900) != (r[0x4eb] & 0x10 != 0),
            // The hardware counts in halves.
            bias: (r[0x372] & 1 != 0 && topology == Topology::Triangles && !is_sprite).then(|| Bias {
                constant: (float(r, 0x56f) / 2.0).clamp(-1e9, 1e9) as i32,
                slope: r[0x55b],
                most: r[0x61f],
            }),
        };
        let has = depth_parts(r);
        let stencil = stencil(r)?.filter(|_| has.1);
        let tested = r[0x4b3] & 1 != 0 && has.0;
        let compare = if tested { comparison(r[0x4c3])? } else { Compare::Always };
        let write = tested && r[0x4ba] & 1 != 0;
        let depth_at = |at: Option<u64>| {
            at.filter(|_| tested || stencil.is_some()).map(|at| Depth { at, compare, write, stencil })
        };
        let blend_constant = std::array::from_fn(|i| float(r, 0x4c7 + i));
        // Only simple draws can wait for more instances.
        let is_simple = middle.is_none() && !writes;
        let mut held = Vec::new();
        let vertices = kept.unwrap_or_else(|| Arc::new(vertices.into()));
        let indices = known.map_or_else(|| numbers_of(&indices), |known| known.indices.clone());
        // Targets that nobody has at the end only keep passes from going on.
        let used = kinds.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
        state.colors.truncate(used);
        // Move the buffers directly into the common single-step draw.
        let mut steps = steps.into_iter();
        let mut first = steps.next().unwrap();
        first.targets.truncate(used);
        let mut draw = Draw {
            program,
            state,
            targets: first.targets,
            size: first.size,
            depth: depth_at(first.depth),
            area: area_of(first.size),
            blend_constant,
            setup: own,
            constants,
            textures,
            storage,
            images,
            vertices,
            instanced,
            rows,
            instances: 1,
            counted: self.counted.take(),
            indices,
            group: self.counters.group(),
        };
        let mut submit = |draw| {
            if is_simple {
                held.push(draw);
            } else if let Some(renderer) = host.renderer() {
                renderer.draw(draw);
            }
        };
        for mut step in steps {
            step.targets.truncate(used);
            let mut next = Draw {
                targets: step.targets,
                size: step.size,
                depth: depth_at(step.depth),
                area: area_of(step.size),
                counted: None,
                ..draw.clone()
            };
            // Only the first draw needs to upload storage.
            next.storage.iter_mut().for_each(|s| s.data = None);
            let header = setup(r, step.size, ids, step.layer);
            next.setup[..header.len()].copy_from_slice(&header);
            submit(draw);
            draw = next;
        }
        submit(draw);
        if !held.is_empty() {
            self.hold(r, host, held, once, indexed, points.most);
        }
        self.wrote(&stages);
        Ok(())
    }

    /// Part of a constant buffer. What is not there is zero.
    fn read_constants(&self, host: &dyn Host, stage: Stage, buffer: u32, from: u32, size: usize) -> Vec<u8> {
        let mut data = vec![0; size];
        if let Some(&(at, length)) = self.constants[stage_index(stage)].get(buffer as usize) {
            let size = size.min(length.saturating_sub(from) as usize);
            if size != 0 && !host.read(at + from as u64, &mut data[..size]) {
                data.fill(0);
            }
        }
        data
    }

    fn shader(&mut self, r: &Registers, host: &mut dyn Host, stage: Stage, at: usize) -> Result<(usize, Rc<Shader>), String> {
        if r[at] & 1 == 0 && stage == Stage::Fragment {
            return Ok((0, Rc::new(Shader::nothing())));
        }
        // The vertex stage is always on, whatever its switch says.
        if r[at] & 1 == 0 && stage != Stage::Vertex {
            return Err(format!("a program without a {stage:?} stage"));
        }
        self.shader_at(host, stage, address(r, 0x582).wrapping_add(r[at + 1] as u64))
    }

    fn shader_at(&mut self, host: &mut dyn Host, stage: Stage, from: u64) -> Result<(usize, Rc<Shader>), String> {
        const UNTRANSLATED: &str = "a shader that could not be translated";
        let key = (from, stage);
        if let Some(known) = self.shaders.get_mut(&key) {
            if known.code.is_same(host, from) {
                return known.shader.clone().ok_or_else(|| UNTRANSLATED.into());
            }
        }
        const PIECE: usize = 0x100;
        let mut code = code_at(host, from);
        // Compute programs start without a header.
        let missing = if stage == Stage::Compute { shader::HEADER_SIZE } else { 0 };
        let whole: Vec<u8> = std::iter::repeat_n(0, missing).chain(code.iter().copied()).collect();
        let shader = match shader::translate(stage, &whole) {
            Ok(shader) => {
                code.truncate(shader.size - missing);
                self.translated += 1;
                self.origins.add(self.translated, &[&whole[..shader.size.min(whole.len())]]);
                renegadelog::counts::SHADERS.add(1);
                renegadelog::debug!(Shader, "Translated shader {}, {stage:?}, {} bytes", self.translated, shader.size);
                Some((self.translated, Rc::new(shader)))
            }
            Err(error) => {
                code.truncate(PIECE);
                self.report(format!("a {stage:?} shader: {error}"));
                renegadelog::debug!(Shader, "It is at {from:#x}, starts with {:x?}", &code[..code.len().min(0x90)]);
                None
            }
        };
        self.shaders.insert(key, Compiled { code: code.into(), shader: shader.clone() });
        shader.ok_or_else(|| UNTRANSLATED.into())
    }

    /// The word that a shader finds its texture with, which has the numbers of the texture and the sampler.
    fn handle(&self, r: &Registers, host: &dyn Host, stage: Stage, handle: Handle) -> u32 {
        let read = |buffer: u32, word: u32| {
            let mut data = [0; 4];
            let place = self.constants[stage_index(stage)].get(buffer as usize);
            if let Some(&(at, _)) = place.filter(|p| word * 4 + 4 <= p.1) {
                if !host.read(at + word as u64 * 4, &mut data) {
                    data = [0; 4];
                }
            }
            u32::from_le_bytes(data)
        };
        let first = read(handle.buffer.unwrap_or(r[0x982] & 0x1f), handle.word);
        first | handle.sampler.map_or(0, |(buffer, word)| read(buffer, word))
    }

    /// A texture without anything in it, for places in the table that programs leave empty.
    fn empty(&mut self, host: &mut dyn Host, is_volume: bool) -> Found {
        const FACES: u32 = 6;
        let layers = if is_volume { 1 } else { FACES };
        let key = TextureKey { at: 0, width: 1, height: 1, format: Format::Rgba8, levels: 1, layers, is_volume };
        if let std::collections::hash_map::Entry::Vacant(entry) = self.textures.entry(key) {
            entry.insert(((0, 0), 0, None));
            if let Some(renderer) = host.renderer() {
                renderer.upload(key, &[0; 4 * FACES as usize][..4 * layers as usize]);
            }
        }
        let sampler = sampler(&[0; 8]);
        Found { key, sampler, sources: [0; 4], kind: Kind::Float }
    }

    /// Finds the texture and sampler of a handle, and where each component comes from.
    fn texture(&mut self, r: &Registers, host: &mut dyn Host, handle: u32, shape: Shape) -> Result<Found, String> {
        let (image, sampler_number) = (handle & 0xf_ffff, handle >> 20);
        let words = |at: u64| {
            let mut data = [0; 32];
            let known = host.read(at, &mut data);
            let words: [u32; 8] = std::array::from_fn(|i| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap()));
            known.then_some(words).ok_or("a texture without a description")
        };
        let t = words(address(r, 0x55d) + image as u64 * 32)?;
        // A 2D placeholder cannot supply six cube faces. Keep the draw and
        // bind the shared zero cube without reading past the single image.
        const TWO_D: u32 = 1;
        let kind = t[4] >> 23 & 15;
        if kind == TWO_D && shape.is_cube() {
            renegadelog::once!(Debug, Gpu, "Using an empty cube for a 2D texture bound to a cube sampler");
            return Ok(self.empty(host, false));
        }
        // An empty place in the table reads as zero everywhere. Programs leave such textures in shaders that do not use them.
        if t[0] & 0x7f == 0 {
            return Ok(self.empty(host, shape == Shape::Volume));
        }
        let s = words(address(r, 0x557) + sampler_number as u64 * 32)?;
        let description = (t, s, shape);
        if let Some(found) = self.looked(host, &description) {
            return Ok(found);
        }
        let sampler = sampler(&s);
        let (mut format, packing) = texture_format(t[0] & 0x7f, t[0] >> 7 & 7, t[4] >> 22 & 1 != 0)?;
        let mut sources: [u32; 4] = std::array::from_fn(|i| t[0] >> (19 + i * 3) & 7);
        if format == Format::Depth {
            // Depth and stencil are different components, and only the stencil has whole numbers.
            const FIRST: u32 = 2;
            const UINT: u32 = 4;
            if let Some(&used) = sources.iter().find(|s| (FIRST..FIRST + 4).contains(*s)) {
                if t[0] >> (7 + (used - FIRST) * 3) & 7 == UINT {
                    format = Format::Stencil;
                }
                sources.iter_mut().filter(|s| **s == used).for_each(|s| *s = FIRST);
            }
        }
        // How much larger or smaller the size to read from is than usual. Hosts have no place for it in a sampler.
        sources[0] |= (level_bias(&s) as u16 as u32) << 16;
        const VOLUME: u32 = 2;
        const CUBE: u32 = 3;
        const LINES: u32 = 4;
        const LAYERS: u32 = 5;
        const LINE_OF_PIXELS: u32 = 6;
        /// Without smaller sizes.
        const SINGLE: u32 = 7;
        const CUBES: u32 = 8;
        if kind > CUBES {
            return Err(format!("a texture of kind {kind}"));
        }
        if t[5] >> 31 == 0 && kind != LINE_OF_PIXELS {
            // Places in it are counted in pixels.
            sources[0] |= 8;
        }
        const MOST: u32 = 16384;
        let (mut width, mut height) = ((t[4] & 0xffff) + 1, (t[5] & 0xffff) + 1);
        let mut deep = (t[5] >> 16 & 0x3fff) + 1;
        let mut line = None;
        if kind == LINE_OF_PIXELS {
            const WIDTH: u32 = 8192;
            let pixels = ((t[4] & 0xffff) | (t[3] & 0xffff) << 16) as u64 + 1;
            line = Some(pixels);
            (width, height, deep) = (pixels.min(WIDTH as u64) as u32, pixels.div_ceil(WIDTH as u64).min(MOST as u64) as u32, 1);
        }
        let layers = match kind {
            CUBE => 6,
            LINES | LAYERS => deep,
            CUBES => deep * 6,
            _ => 1,
        };
        let is_volume = kind == VOLUME;
        let deep = if is_volume { deep } else { 1 };
        if width > MOST || height > MOST || layers > 2048 || deep > 2048 {
            return Err("a texture of a bad size".into());
        }
        if is_volume != (shape == Shape::Volume) || shape.is_cube() && (layers < 6 || width != height) {
            return Err(format!("a texture of kind {kind} that a shader uses as {shape:?}"));
        }
        let start = (t[2] as u64 & 0xffff) << 32 | t[1] as u64;
        let tiled = line.is_none() && matches!(t[2] >> 21 & 7, 3 | 4);
        // All sizes that are there, and the ones to use.
        const MOST_LEVELS: u32 = 15;
        let largest = width.max(height).max(deep).ilog2() + 1;
        let all_levels = if tiled && kind != SINGLE { ((t[3] >> 28) + 1).min(largest).min(MOST_LEVELS) } else { 1 };
        let first = (t[7] & 15).min(all_levels - 1);
        let last = (t[7] >> 4 & 15).clamp(first, all_levels - 1);

        let block = match packing {
            Packing::Astc(w, h) => (w as u32, h as u32),
            Packing::Etc2(_) => (4, 4),
            _ => (format.block(), format.block()),
        };
        let unit = match packing {
            Packing::Astc(..) => 16,
            Packing::Etc2(kind) => kind.block() as u32,
            Packing::Bits44 => 1,
            Packing::None => format.bytes(),
            _ => 2,
        };
        // Bytes in a row, how many rows, and how many slices.
        let sizes = |level: u32| {
            let (columns, rows) = ((width >> level).max(1).div_ceil(block.0), (height >> level).max(1).div_ceil(block.1));
            ((columns * unit) as usize, rows as usize, (deep >> level).max(1) as usize)
        };
        let pitch = if line.is_some() { sizes(0).0 } else { (t[3] as usize & 0xffff) << 5 };
        // Where each level starts in a layer, and how it is laid out.
        let mut layouts = Vec::new();
        let mut stride = 0;
        if tiled {
            let (tall, thick) = (t[3] >> 3 & 7, t[3] >> 6 & 7);
            let (mut block_height, mut block_depth) = (tall, thick);
            for level in 0..all_levels {
                let (row, rows, slices) = sizes(level);
                if level > 0 {
                    // Small levels use smaller blocks.
                    while block_height > 0 && rows <= 4 << block_height {
                        block_height -= 1;
                    }
                    while block_depth > 0 && slices <= 1 << (block_depth - 1) {
                        block_depth -= 1;
                    }
                }
                let layout = Layout::new(row, rows, slices, block_height, block_depth).ok_or("a texture of a bad size")?;
                layouts.push((stride, layout));
                stride += layout.size();
            }
            if layers > 1 {
                stride = stride.next_multiple_of(0x200 << tall << thick);
            }
        } else {
            match t[2] >> 21 & 7 {
                _ if line.is_some() => stride = pitch * sizes(0).1,
                1 | 2 => stride = pitch * sizes(0).1,
                kind => return Err(format!("a texture with layout {kind}")),
            }
        }
        let raw = stride * layers as usize;
        const MOST_BYTES: usize = 1 << 30;
        if raw > MOST_BYTES {
            return Err("a texture of a bad size".into());
        }
        let at = host.locate(start).ok_or("a texture that is not mapped")?;
        let offset = |level: u32| layouts.get(level as usize).map_or(0, |l| l.0);
        let size = |side: u32, level: u32| (side >> level).max(1);
        let key = TextureKey {
            at: at + offset(first) as u64,
            width: size(width, first),
            height: size(height, first),
            format,
            levels: last - first + 1,
            layers: if is_volume { size(deep, first) } else { layers },
            is_volume,
        };
        let found = |key: TextureKey, kind: Kind| Found { key, sampler, sources, kind };

        if format == Format::Stencil {
            // Only the one of a single depth buffer.
            let is_drawn = key.layers == 1 && !is_volume && host.renderer().is_some_and(|r| r.surface(key.at) == Some(Kind::Depth));
            let empty = self.empty(host, is_volume);
            return Ok(if is_drawn { found(TextureKey { levels: 1, ..key }, Kind::Uint) } else { Found { sampler, ..empty } });
        }
        let is_it = |kind: &Kind| *kind != Kind::Depth || format.can_be_depth();
        if let Some(renderer) = host.renderer().filter(|_| !is_volume || format != Format::Depth) {
            if key.layers == 1 && key.levels == 1 && !is_volume {
                if let Some(kind) = renderer.surface(key.at).filter(is_it).filter(|_| renderer.can_be(key.at, [key.width, key.height], format)) {
                    self.remember(description, found(key, kind), start, at, raw, Some(kind));
                    return Ok(found(key, kind));
                }
            } else if renderer.has_surfaces(at, raw.max(1) as u64) {
                let mut parts = Vec::new();
                let mut drawn = None;
                let mut wanted = 0;
                for level in first..=last {
                    // Smaller levels of a volume have fewer slices.
                    let count = if is_volume { size(deep, level) } else { layers };
                    wanted += count;
                    for layer in 0..count {
                        let inside = match layouts.get(level as usize).filter(|_| is_volume) {
                            Some((_, layout)) => layout.slice(layer as usize),
                            None => layer as usize * stride,
                        };
                        let at = at + (inside + offset(level)) as u64;
                        let is_new = !renderer.can_be_part(at, [size(width, level), size(height, level)], format);
                        if let Some(kind) = renderer.surface(at).filter(is_it).filter(|_| !is_new) {
                            drawn = drawn.or(Some(kind));
                            parts.push(Part { at, level: level - first, layer });
                        }
                    }
                }
                if let Some(drawn) = drawn {
                    // One size of something flat was drawn, and the smaller ones never are.
                    if key.layers == 1 && !is_volume && parts.len() == 1 && parts[0].level == 0 {
                        return Ok(found(TextureKey { levels: 1, ..key }, drawn));
                    }
                    let key = if drawn == Kind::Depth { TextureKey { format: Format::Depth, ..key } } else { key };
                    let is_whole = parts.len() as u32 == wanted;
                    if !is_whole && key.format != Format::Depth {
                        self.load(host, start, raw, key, |data| {
                            unpack(data, &layouts, first..=last, stride, layers, pitch, &sizes, (width, height), packing, format)
                        })?;
                    }
                    if let Some(renderer) = host.renderer() {
                        renderer.compose(key, &parts);
                    }
                    let found = found(key, key.format.kind());
                    if is_whole || key.format == Format::Depth {
                        self.remember_composed(host, description, found, start, at, raw);
                    }
                    return Ok(found);
                }
            }
        }
        if format == Format::Depth {
            // Nothing was drawn there yet.
            let empty = self.empty(host, false);
            return Ok(Found { sampler, ..empty });
        }
        self.load(host, start, raw, key, |data| {
            unpack(data, &layouts, first..=last, stride, layers, pitch, &sizes, (width, height), packing, format)
        })?;
        self.remember(description, found(key, format.kind()), start, at, raw, None);
        Ok(found(key, format.kind()))
    }

    /// Gives a texture to the renderer, unless it has it already. `unpack` makes pixels in lines of what is in memory.
    fn load(
        &mut self,
        host: &mut dyn Host,
        at: u64,
        raw: usize,
        key: TextureKey,
        unpack: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        self.settle_for(host, [(at, raw as u64)]);
        let known = self.textures.get(&key).copied();
        let right = (self.list, host.writes());
        if known.is_some_and(|k| k.0 .0 == self.list && host.unwritten(at, raw, k.0 .1)) {
            return Ok(());
        }
        if let Some((_, hash, watch)) = known.filter(|k| host.unchanged(at, raw, k.2)) {
            self.textures.insert(key, (right, hash, watch));
            return Ok(());
        }
        // Before reading, so that nothing gets lost in between.
        renegadelog::count!("watch textures", raw);
        let watch = host.watch(at, raw);
        let mut data = Buffer::new(raw);
        if !host.read(at, &mut data) {
            return Err("a texture that is not mapped".into());
        }
        let hash = crate::fingerprint::of(&data);
        if self.textures.insert(key, (right, hash, watch)).is_none_or(|k| k.1 != hash) {
            let pixels = unpack(&data)?;
            if let Some(renderer) = host.renderer() {
                renderer.upload(key, &pixels);
            }
        }
        Ok(())
    }
}

/// Where the constant buffers of a stage are.
fn stage_index(stage: Stage) -> usize {
    match stage {
        Stage::Vertex => 0,
        Stage::Control => 1,
        Stage::Evaluation => 2,
        Stage::Geometry => 3,
        Stage::Fragment => 4,
        Stage::Compute => 5,
    }
}

/// Memory from the start of a program to somewhere behind its end.
fn code_at(host: &dyn Host, from: u64) -> Vec<u8> {
    const PIECE: usize = 0x100;
    const MOST: usize = 0x1_0000;
    let mut code = Vec::new();
    while code.len() < MOST {
        let mut piece = [0; PIECE];
        if !host.read(from + code.len() as u64, &mut piece) {
            break;
        }
        code.extend_from_slice(&piece);
    }
    code
}

/// A texture that a shader uses in a draw.
#[derive(Clone, Copy)]
struct Found {
    key: TextureKey,
    sampler: Sampler,
    sources: [u32; 4],
    kind: Kind,
}

/// Formats that the host does not have, and that become `Rgba8`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Packing {
    None,
    Astc(usize, usize),
    /// These become `R16` and `Rg16` if they are numbers.
    Etc2(etc2::Kind),
    /// Red, green and blue from the lowest bit on, and alpha if there is some.
    Bits565,
    Bits5551,
    Bits4444,
    /// The one bit comes first.
    Bits1555,
    /// Green has no more than the others.
    Bits556,
    /// Two in a byte.
    Bits44,
}

impl Packing {
    fn expand(self, pixels: &[u8]) -> Vec<u8> {
        let wide = |v: u32, bits: u32| (v * 255 / ((1 << bits) - 1)) as u8;
        if self == Packing::Bits44 {
            return pixels.iter().flat_map(|&v| [wide(v as u32 & 15, 4), wide(v as u32 >> 4, 4), 0, 255]).collect();
        }
        let expand = |c: &[u8]| {
            let v = u16::from_le_bytes([c[0], c[1]]) as u32;
            match self {
                Packing::Bits565 => [wide(v & 31, 5), wide(v >> 5 & 63, 6), wide(v >> 11, 5), 255],
                Packing::Bits5551 => [wide(v & 31, 5), wide(v >> 5 & 31, 5), wide(v >> 10 & 31, 5), wide(v >> 15, 1)],
                Packing::Bits1555 => [wide(v & 1, 1), wide(v >> 1 & 31, 5), wide(v >> 6 & 31, 5), wide(v >> 11, 5)],
                Packing::Bits556 => [wide(v & 31, 5), wide(v >> 5 & 31, 5), wide(v >> 10, 6), 255],
                _ => [wide(v & 15, 4), wide(v >> 4 & 15, 4), wide(v >> 8 & 15, 4), wide(v >> 12, 4)],
            }
        };
        pixels.chunks_exact(2).flat_map(expand).collect()
    }
}

/// Lines of pixels of all levels, with all layers of a level together.
#[allow(clippy::too_many_arguments)]
fn unpack(
    data: &[u8],
    layouts: &[(usize, Layout)],
    levels: std::ops::RangeInclusive<u32>,
    stride: usize,
    layers: u32,
    pitch: usize,
    sizes: &dyn Fn(u32) -> (usize, usize, usize),
    (width, height): (u32, u32),
    packing: Packing,
    format: Format,
) -> Result<Vec<u8>, String> {
    let mut all = Vec::new();
    for level in levels {
        let (row, rows, slices) = sizes(level);
        for layer in 0..layers as usize {
            for slice in 0..slices {
                let mut pixels = Buffer::new(row * rows);
                for (y, line) in pixels.chunks_exact_mut(row).enumerate() {
                    match layouts.get(level as usize) {
                        Some((start, layout)) => layout.read_line(&data[layer * stride + start..], 0, 0, y, slice, line),
                        None => line.copy_from_slice(data.get(y * pitch..y * pitch + row).ok_or("a texture of a bad size")?),
                    }
                }
                let size = |side: u32| (side >> level).max(1) as usize;
                match packing {
                    Packing::Astc(w, h) => {
                        let srgb = format == Format::Rgba8Srgb;
                        all.extend(crate::astc::decode(&pixels, size(width), size(height), (w, h), srgb));
                    }
                    Packing::Etc2(kind) => all.extend(crate::etc2::decode(&pixels, size(width), size(height), kind)),
                    Packing::None => all.extend_from_slice(&pixels),
                    packing => all.extend(packing.expand(&pixels)),
                }
            }
        }
    }
    Ok(all)
}

/// What a sampler adds to the level, with 8 bits after the point.
fn level_bias(s: &[u32; 8]) -> i16 {
    ((s[1] >> 12 << 19) as i32 >> 19) as i16
}

fn sampler(s: &[u32; 8]) -> Sampler {
    let wrap = |v: u32| match v & 7 {
        0 => Wrap::Repeat,
        1 => Wrap::Mirror,
        3 => Wrap::Border,
        _ => Wrap::Clamp,
    };
    use Compare::*;
    // Levels have 8 bits after the point.
    let level = |v: u32| (v & 0xfff) as u16;
    let color = |i: usize| f32::from_bits(s[4 + i]);
    Sampler {
        wrap: [wrap(s[0]), wrap(s[0] >> 3), wrap(s[0] >> 6)],
        border: match (color(3) > 0.5, color(0) > 0.5) {
            (false, _) => Border::Transparent,
            (true, false) => Border::Black,
            (true, true) => Border::White,
        },
        linear_magnify: s[1] & 3 == 2,
        linear_minify: s[1] >> 4 & 3 == 2,
        linear_levels: match s[1] >> 6 & 3 {
            2 => Some(false),
            3 => Some(true),
            _ => None,
        },
        levels: [level(s[2]), level(s[2] >> 12).max(level(s[2]))],
        compare: [Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always][(s[0] >> 10 & 7) as usize],
        anisotropy: [1, 2, 4, 4, 8, 8, 8, 16][(s[0] >> 20 & 7) as usize],
    }
}

/// The format of a texture, by its number and what its numbers mean.
fn texture_format(format: u32, numbers: u32, srgb: bool) -> Result<(Format, Packing), String> {
    use Format::*;
    let astc = match format {
        0x40 => (4, 4),
        0x41 => (5, 5),
        0x42 => (6, 6),
        0x44 => (8, 8),
        0x45 => (10, 10),
        0x46 => (12, 12),
        0x50 => (5, 4),
        0x51 => (6, 5),
        0x52 => (8, 6),
        0x53 => (10, 8),
        0x54 => (12, 10),
        0x55 => (8, 5),
        0x56 => (10, 5),
        0x57 => (10, 6),
        _ => (0, 0),
    };
    if astc.0 != 0 {
        return Ok((if srgb { Rgba8Srgb } else { Rgba8 }, Packing::Astc(astc.0, astc.1)));
    }
    let packing = match format {
        0x15 => Packing::Bits565,
        0x14 => Packing::Bits5551,
        0x12 => Packing::Bits4444,
        0x13 => Packing::Bits1555,
        0x16 => Packing::Bits556,
        0x1e => Packing::Bits44,
        0x06 => Packing::Etc2(etc2::Kind::Color),
        0x0a => Packing::Etc2(etc2::Kind::Holes),
        0x0b => Packing::Etc2(etc2::Kind::Alpha),
        _ => Packing::None,
    };
    if packing != Packing::None {
        return Ok((if srgb { Rgba8Srgb } else { Rgba8 }, packing));
    }
    if let 0x19 | 0x1a = format {
        let (two, signed) = (format == 0x1a, numbers == 1);
        let format = match (two, signed) {
            (false, false) => R16,
            (false, true) => R16Snorm,
            (true, false) => Rg16,
            (true, true) => Rg16Snorm,
        };
        return Ok((format, Packing::Etc2(etc2::Kind::Numbers { two, signed })));
    }
    // With signs, without, as whole numbers with and without signs, and as floats.
    let of = |all: [Option<Format>; 5]| match numbers {
        1 => all[0],
        2 | 6 => all[1],
        3 => all[2],
        4 => all[3],
        7 => all[4],
        _ => None,
    };
    let pick = |plain: Format, with_srgb: Format| Some(if srgb { with_srgb } else { plain });
    let found = match format {
        0x01 => of([None, None, Some(Rgba32Sint), Some(Rgba32Uint), Some(Rgba32Float)]),
        0x03 => of([Some(Rgba16Snorm), Some(Rgba16), Some(Rgba16Sint), Some(Rgba16Uint), Some(Rgba16Float)]),
        0x04 => of([None, None, Some(Rg32Sint), Some(Rg32Uint), Some(Rg32Float)]),
        // The one without alpha says so in where its parts come from.
        0x07 | 0x08 => of([Some(Rgba8Snorm), pick(Rgba8, Rgba8Srgb), Some(Rgba8Sint), Some(Rgba8Uint), None]),
        0x09 => of([None, Some(Rgb10A2), None, Some(Rgb10A2Uint), None]),
        0x0c => of([Some(Rg16Snorm), Some(Rg16), Some(Rg16Sint), Some(Rg16Uint), Some(Rg16Float)]),
        0x0f => of([None, None, Some(R32Sint), Some(R32Uint), Some(R32Float)]),
        0x10 => Some(Bc6Signed),
        0x11 => Some(Bc6),
        0x17 => pick(Bc7, Bc7Srgb),
        0x18 => of([Some(Rg8Snorm), Some(Rg8), Some(Rg8Sint), Some(Rg8Uint), None]),
        0x1b => of([Some(R16Snorm), Some(R16), Some(R16Sint), Some(R16Uint), Some(R16Float)]),
        0x1d => of([Some(R8Snorm), Some(R8), Some(R8Sint), Some(R8Uint), None]),
        0x20 => Some(Rgb9E5),
        0x21 => Some(Rg11B10Float),
        0x24 => pick(Bc1, Bc1Srgb),
        0x25 => pick(Bc2, Bc2Srgb),
        0x26 => pick(Bc3, Bc3Srgb),
        0x27 => Some(if numbers == 1 { Bc4Snorm } else { Bc4 }),
        0x28 => Some(if numbers == 1 { Bc5Snorm } else { Bc5 }),
        0x2f => Some(R32Float),
        0x3a => Some(R16),
        // Depth with a stencil.
        0x0e | 0x29..=0x2b | 0x30 => Some(Depth),
        _ => None,
    };
    let unknown = || format!("a texture of format {format:#x} with numbers of type {numbers}");
    found.map(|f| (f, Packing::None)).ok_or_else(unknown)
}

fn intersect(a: Area, b: Area) -> Area {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let right = (a[0] + a[2]).min(b[0].saturating_add(b[2]));
    let bottom = (a[1] + a[3]).min(b[1].saturating_add(b[3]));
    [x, y, right.saturating_sub(x), bottom.saturating_sub(y)]
}

fn scissor(r: &Registers) -> Area {
    if r[0x380] & 1 == 0 {
        return [0, 0, u32::MAX, u32::MAX];
    }
    let ((left, right), (top, bottom)) = (halves(r[0x381]), halves(r[0x382]));
    let (top, bottom) = match clip_height(r) {
        Some(height) => (height.saturating_sub(bottom), height.saturating_sub(top)),
        None => (top, bottom),
    };
    [left, top, right.saturating_sub(left), bottom.saturating_sub(top)]
}

/// The height from which lines are counted, if they are counted from the bottom.
fn clip_height(r: &Registers) -> Option<u32> {
    (r[0x4eb] & 1 != 0).then_some(r[0x3fe] >> 16)
}

/// The viewport's scale and center from top to bottom.
fn vertical(r: &Registers) -> (f32, f32) {
    let (scale, center) = (float(r, 0x281), float(r, 0x284));
    clip_height(r).map_or((scale, center), |height| (-scale, height as f32 - center))
}

/// What the viewport covers, as far as whole pixels go.
fn viewport_area(r: &Registers) -> Area {
    let side = |scale: f32, center: f32| {
        let (from, to) = ((center - scale.abs()).floor().max(0.0), (center + scale.abs()).ceil().max(0.0));
        (from as u32, (to - from).max(0.0) as u32)
    };
    let (down, middle) = vertical(r);
    let (x, y) = (side(float(r, 0x280), float(r, 0x283)), side(down, middle));
    [x.0, y.0, x.1, y.1]
}

/// Scale and offset that take clip space through the guest's viewport to clip space for the whole target.
/// The numbers of the first vertex and the instance follow.
fn setup(r: &Registers, [width, height]: [u32; 2], [vertex, instance]: [u32; 2], layer: u32) -> Vec<u8> {
    let (w, h) = (width as f32 / 2.0, height as f32 / 2.0);
    let (down, middle) = vertical(r);
    // The last number is how many times larger the target is here, which only the renderer knows.
    let scale = [float(r, 0x280) / w, -down / h, float(r, 0x282), 1.0];
    let offset = [float(r, 0x283) / w - 1.0, 1.0 - middle / h, float(r, 0x285), 0.0];
    let mut out = Vec::with_capacity(256);
    scale.iter().chain(&offset).for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    [vertex, instance, r[0x4c4], layer].iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    out
}

pub(crate) fn target(r: &Registers, host: &dyn Host, index: usize, layer: u32) -> Result<Option<Target>, String> {
    let r = &r[0x200 + index.min(7) * 0x10..];
    use Format::*;
    let format = match r[4] {
        0 => return Ok(None),
        0xc0 | 0xc3 => Rgba32Float,
        0xc1 | 0xc4 => Rgba32Sint,
        0xc2 | 0xc5 => Rgba32Uint,
        0xc6 => Rgba16,
        0xc7 => Rgba16Snorm,
        0xc8 => Rgba16Sint,
        0xc9 => Rgba16Uint,
        0xca | 0xce => Rgba16Float,
        0xcb => Rg32Float,
        0xcc => Rg32Sint,
        0xcd => Rg32Uint,
        0xcf | 0xe6 => Bgra8,
        0xd0 | 0xe7 => Bgra8Srgb,
        0xd1 => Rgb10A2,
        0xd2 => Rgb10A2Uint,
        0xd5 | 0xf9 => Rgba8,
        0xd6 | 0xfa => Rgba8Srgb,
        0xd7 => Rgba8Snorm,
        0xd8 => Rgba8Sint,
        0xd9 => Rgba8Uint,
        0xda => Rg16,
        0xdb => Rg16Snorm,
        0xdc => Rg16Sint,
        0xdd => Rg16Uint,
        0xde => Rg16Float,
        0xe0 => Rg11B10Float,
        0xe3 => R32Sint,
        0xe4 => R32Uint,
        0xe5 => R32Float,
        // Of 16 bits in memory, and more precise here.
        0xe8 | 0xe9 | 0xf8 => Rgba8,
        0xea => Rg8,
        0xeb => Rg8Snorm,
        0xec => Rg8Sint,
        0xed => Rg8Uint,
        0xee => R16,
        0xef => R16Snorm,
        0xf0 => R16Sint,
        0xf1 => R16Uint,
        0xf2 => R16Float,
        0xf3 => R8,
        0xf4 => R8Snorm,
        0xf5 => R8Sint,
        0xf6 => R8Uint,
        format => return Err(format!("a color target of format {format:#x}")),
    };
    let bytes = if matches!(r[4], 0xe8 | 0xe9 | 0xf8) { 2 } else { format.bytes() };
    // Lines that follow each other in memory give their width in bytes.
    let is_linear = r[5] >> 12 & 1 != 0;
    let width = if is_linear { r[2] / bytes } else { r[2] };
    // One layer of several, or one slice of a volume.
    let layer = r[8] as u64 + layer as u64;
    let layer = if r[5] >> 16 & 1 != 0 && !is_linear {
        let (tall, thick) = (r[5] >> 4 & 7, r[5] >> 8 & 7);
        let depth = (r[6] as usize & 0xffff).max(layer as usize + 1);
        let layout = Layout::new((width * bytes) as usize, r[3] as usize, depth, tall, thick);
        layout.ok_or("a color target of a bad size")?.slice(layer as usize) as u64
    } else {
        layer * (r[7] as u64 * 4)
    };
    let Some(at) = host.locate(address(r, 0) + layer) else { return Err("a color target that is not mapped".into()) };
    const MOST: u32 = 8192;
    if !(1..=MOST).contains(&width) || !(1..=MOST).contains(&r[3]) {
        return Err("a color target of a bad size".into());
    }
    Ok(Some(Target { at, width, height: r[3], format }))
}

/// Whether the depth buffer has a depth, and a stencil.
fn depth_parts(r: &Registers) -> (bool, bool) {
    match r[0x3fa] {
        // 16, 24 and 32 bits of depth alone.
        0x13 | 0x15 | 0x0a => (true, false),
        0x17 => (false, true),
        _ => (true, true),
    }
}

/// Address and size.
fn depth_buffer(r: &Registers, host: &dyn Host, layer: u32) -> Option<(u64, [u32; 2])> {
    let layer = ((r[0x5e7] & 0xffff) as u64 + layer as u64) * (r[0x3fc] as u64 * 4);
    let at = host.locate(address(r, 0x3f8) + layer)?;
    let size = [r[0x48a], r[0x48b]];
    (r[0x54e] & 1 != 0 && size.iter().all(|s| (1..=8192).contains(s))).then_some((at, size))
}

fn indices(r: &Registers, host: &dyn Host) -> Result<Vec<u32>, String> {
    let (first, count) = (r[0x5f7] as u64, r[0x5f8] as usize);
    let size = 1usize << r[0x5f6].min(2);
    const MOST: usize = 1 << 24;
    if count > MOST {
        return Err("too many indices".into());
    }
    let mut data = vec![0; count * size];
    if count != 0 && !host.read(address(r, 0x5f2) + first * size as u64, &mut data) {
        return Err("indices that are not mapped".into());
    }
    let word = |c: &[u8]| c.iter().rev().fold(0, |v, &b| v << 8 | b as u32);
    Ok(data.chunks_exact(size).map(word).collect())
}

/// Turns every kind of primitive into lists of points, lines or triangles.
fn assemble(kind: u32, vertices: &[u32], restart: Option<u32>) -> Result<(Topology, Vec<u32>), String> {
    let mut out = Vec::with_capacity(vertices.len() * 3);
    let topology = match kind {
        0 => Topology::Points,
        1..=3 => Topology::Lines,
        4..=9 => Topology::Triangles,
        _ => return Err(format!("primitives of kind {kind}")),
    };
    for v in vertices.split(|&v| Some(v) == restart) {
        match kind {
            0 => out.extend_from_slice(v),
            1 => out.extend_from_slice(&v[..v.len() / 2 * 2]),
            2 | 3 => {
                v.windows(2).for_each(|w| out.extend_from_slice(w));
                if let (2, [first, .., last]) = (kind, v) {
                    out.extend_from_slice(&[*last, *first]);
                }
            }
            4 => out.extend_from_slice(&v[..v.len() / 3 * 3]),
            5 => {
                for (i, w) in v.windows(3).enumerate() {
                    // Every second triangle is the other way around.
                    out.extend_from_slice(&if i % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] });
                }
            }
            6 | 9 => {
                for w in v.get(1..).unwrap_or(&[]).windows(2) {
                    out.extend_from_slice(&[v[0], w[0], w[1]]);
                }
            }
            7 => v.chunks_exact(4).for_each(|q| out.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]])),
            _ => {
                for q in v.windows(4).step_by(2) {
                    out.extend_from_slice(&[q[0], q[1], q[3], q[0], q[3], q[2]]);
                }
            }
        }
    }
    Ok((topology, out))
}

/// Reads vertices and unpacks each attribute to 4 words. An instance has its number and what to add to it.
fn fetch(
    r: &Registers,
    host: &dyn Host,
    attributes: &[u32],
    numbers: Range<u32>,
    [instance, first]: [u32; 2],
) -> Result<Vec<u8>, String> {
    let count = numbers.len();
    let stride_out = attributes.len() * 16;
    let mut out = vec![0; count * stride_out];
    let mut buffers: HashMap<usize, (Vec<u8>, usize)> = HashMap::default();
    for (slot, &attribute) in attributes.iter().enumerate() {
        let a = r[0x458 + attribute as usize];
        let (buffer, offset) = ((a & 0x1f) as usize, (a >> 7 & 0x3fff) as usize);
        let array = &r[0x700 + buffer * 4..];
        if array[0] >> 12 & 1 == 0 || a >> 6 & 1 != 0 || a >> 21 & 0x3f == 0 {
            for v in out.chunks_exact_mut(stride_out) {
                put_words(&mut v[slot * 16..], [0, 0, 0, 1f32.to_bits()]);
            }
            continue;
        }
        let layout = VertexFormat::new(a >> 21 & 0x3f, a >> 27 & 7)
            .ok_or_else(|| format!("a vertex format ({:#x}, {})", a >> 21 & 0x3f, a >> 27 & 7))?;
        let default = [0, 0, 0, if layout.is_integer() { 1 } else { 1f32.to_bits() }];
        // The same for all vertices, and new only after some instances.
        let instanced = r[0x620 + buffer] & 1 != 0;
        let stride = (array[0] & 0xfff) as usize;
        let start = if instanced { first + instance.checked_div(array[3]).unwrap_or(0) } else { numbers.start };
        let (stride, count) = if instanced { (0, 1) } else { (stride, count) };
        let (data, _) = buffers.entry(buffer).or_insert_with(|| {
            let start = address(array, 1) + start as u64 * (array[0] & 0xfff) as u64;
            // The limit is the last byte.
            let end = address(r, 0x7c0 + buffer * 2) + 1;
            let mut data = vec![0; end.saturating_sub(start).min((count * stride + 0x1000) as u64) as usize];
            if !data.is_empty() && !host.read(start, &mut data) {
                data.clear();
            }
            (data, stride)
        });
        let source = vertices::Source { data, offset, stride, layout, reversed: a >> 31 != 0, default };
        source.unpack(&mut out, slot * 16, stride_out);
    }
    Ok(out)
}

fn put_words(out: &mut [u8], words: [u32; 4]) {
    for (to, word) in out.chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&word.to_le_bytes());
    }
}

/// How an attribute is packed.
struct VertexFormat {
    /// Bits of each component.
    bits: &'static [u32],
    kind: u32,
}

impl VertexFormat {
    fn new(size: u32, kind: u32) -> Option<VertexFormat> {
        let bits: &[u32] = match size {
            0x01 => &[32; 4],
            0x02 => &[32; 3],
            0x04 => &[32; 2],
            0x12 => &[32],
            0x03 => &[16; 4],
            0x05 => &[16; 3],
            0x0f => &[16; 2],
            0x1b => &[16],
            0x0a => &[8; 4],
            0x13 => &[8; 3],
            0x18 => &[8; 2],
            0x1d => &[8],
            0x30 => &[10, 10, 10, 2],
            0x31 if kind == 7 => &[11, 11, 10],
            _ => return None,
        };
        let known = (1..=6).contains(&kind) && bits[0] <= 32 || kind == 7 && matches!(bits[0], 11 | 16 | 32);
        known.then_some(VertexFormat { bits, kind })
    }

    fn is_integer(&self) -> bool {
        matches!(self.kind, 3 | 4)
    }

    fn size(&self) -> usize {
        self.bits.iter().sum::<u32>() as usize / 8
    }

    fn unpack(&self, bytes: &[u8], reversed: bool, default: [u32; 4]) -> [u32; 4] {
        let mut all = [0; 16];
        all[..bytes.len()].copy_from_slice(bytes);
        let mut all = u128::from_le_bytes(all);
        let mut out = default;
        for (out, &bits) in out.iter_mut().zip(self.bits) {
            let most = ((1u64 << bits) - 1) as u32;
            let v = all as u32 & most;
            all >>= bits;
            let signed = ((v << (32 - bits)) as i32) >> (32 - bits);
            *out = match self.kind {
                1 => (signed as f32 / (most >> 1) as f32).max(-1.0).to_bits(),
                2 => (v as f32 / most as f32).to_bits(),
                3 => signed as u32,
                4 => v,
                5 => (v as f32).to_bits(),
                6 => (signed as f32).to_bits(),
                _ if bits == 16 => half(v).to_bits(),
                // The same without a sign and with a shorter fraction.
                _ if bits < 16 => half(v << (15 - bits)).to_bits(),
                _ => v,
            };
        }
        if reversed {
            out.swap(0, 2);
        }
        out
    }
}

/// A float of 16 bits.
fn half(v: u32) -> f32 {
    let (exponent, fraction) = (v >> 10 & 31, v & 0x3ff);
    let size = match exponent {
        0 => fraction as f32 / (1u32 << 24) as f32,
        31 => f32::from_bits(0x7f80_0000 | fraction << 13),
        _ => f32::from_bits((exponent + 112) << 23 | fraction << 13),
    };
    if v >> 15 & 1 != 0 { -size } else { size }
}

fn comparison(v: u32) -> Result<Compare, String> {
    // Numbered as in OpenGL or as in Direct3D.
    let index = match v {
        0x200..=0x207 => v - 0x200,
        1..=8 => v - 1,
        _ => return Err(format!("comparison {v:#x}")),
    };
    use Compare::*;
    Ok([Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always][index as usize])
}

fn operation(v: u32) -> Result<Operation, String> {
    Ok(match v {
        1 | 0x8006 => Operation::Add,
        2 | 0x800a => Operation::Subtract,
        3 | 0x800b => Operation::ReverseSubtract,
        4 | 0x8007 => Operation::Min,
        5 | 0x8008 => Operation::Max,
        _ => return Err(format!("blending with operation {v:#x}")),
    })
}

fn factor(v: u32) -> Result<Factor, String> {
    Ok(match v {
        0x01 | 0x4000 => Factor::Zero,
        0x02 | 0x4001 => Factor::One,
        0x03 | 0x4300 => Factor::Source,
        0x04 | 0x4301 => Factor::OneMinusSource,
        0x05 | 0x4302 => Factor::SourceAlpha,
        0x06 | 0x4303 => Factor::OneMinusSourceAlpha,
        0x07 | 0x4304 => Factor::TargetAlpha,
        0x08 | 0x4305 => Factor::OneMinusTargetAlpha,
        0x09 | 0x4306 => Factor::Target,
        0x0a | 0x4307 => Factor::OneMinusTarget,
        0x0b | 0x4308 => Factor::SourceAlphaSaturated,
        0x61 | 0xc001 => Factor::Constant,
        0x62 | 0xc002 => Factor::OneMinusConstant,
        _ => return Err(format!("blending with factor {v:#x}")),
    })
}

fn stencil_operation(v: u32) -> Result<StencilOperation, String> {
    use StencilOperation::*;
    Ok(match v {
        1 | 0x1e00 => Keep,
        0 | 2 => Zero,
        3 | 0x1e01 => Replace,
        4 | 0x1e02 => Increment,
        5 | 0x1e03 => Decrement,
        6 | 0x150a => Invert,
        7 | 0x8507 => IncrementWrap,
        8 | 0x8508 => DecrementWrap,
        _ => return Err(format!("stencil operation {v:#x}")),
    })
}

fn stencil(r: &Registers) -> Result<Option<Stencil>, String> {
    if r[0x4e0] & 1 == 0 {
        return Ok(None);
    }
    let face = |at: usize| {
        Ok::<_, String>(StencilFace {
            fail: stencil_operation(r[at])?,
            depth_fail: stencil_operation(r[at + 1])?,
            pass: stencil_operation(r[at + 2])?,
            compare: comparison(r[at + 3])?,
        })
    };
    let front = face(0x4e1)?;
    let back = if r[0x565] & 1 != 0 { face(0x566)? } else { front };
    // The host has these only once for both sides.
    let [reference, read_mask, write_mask] = [0x4e5, 0x4e6, 0x4e7].map(|i| r[i] as u8);
    Ok(Some(Stencil { front, back, read_mask, write_mask, reference }))
}

fn blend(r: &Registers, index: usize) -> Result<Option<(BlendPart, BlendPart)>, String> {
    if r[0x4d8 + index] & 1 == 0 {
        return Ok(None);
    }
    // One setting for all targets, or one for each.
    let [op, src, dst, op_a, src_a, dst_a] = if r[0x4b9] & 1 == 0 {
        [0x4d0, 0x4d1, 0x4d2, 0x4d3, 0x4d4, 0x4d6].map(|i| r[i])
    } else {
        std::array::from_fn(|i| r[0x781 + index * 8 + i])
    };
    let color = (operation(op)?, factor(src)?, factor(dst)?);
    // There is a switch for whether alpha has its own, but drivers leave it off and still count on what they set here.
    let alpha = if op_a != 0 { (operation(op_a)?, factor(src_a)?, factor(dst_a)?) } else { color };
    Ok(Some((color, alpha)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_placeholder_uses_one_shared_cube() {
        struct Descriptor(u32);
        impl Host for Descriptor {
            fn read(&self, at: u64, out: &mut [u8]) -> bool {
                out.fill(0);
                if at == 0x1000 {
                    assert_eq!(out.len(), 32 * 8 * 6);
                    return true;
                }
                assert_eq!(at, 0);
                out[..4].copy_from_slice(&(0x08u32 | 2 << 7).to_le_bytes());
                out[4..8].copy_from_slice(&0x1000u32.to_le_bytes());
                out[8..12].copy_from_slice(&(1u32 << 21).to_le_bytes());
                out[12..16].copy_from_slice(&1u32.to_le_bytes());
                out[16..20].copy_from_slice(&((self.0 << 23) | 7).to_le_bytes());
                out[20..24].copy_from_slice(&7u32.to_le_bytes());
                true
            }
            fn write(&mut self, _: u64, _: &[u8]) -> bool {
                false
            }
            fn increment_syncpoint(&mut self, _: u32) {}
            fn time(&self) -> u64 {
                0
            }
        }
        let mut gpu = ThreeD::default();
        let mut r = vec![0; 0x2000];
        r[0x558] = 32; // No sampler or pixel reads for a placeholder.
        let cube = gpu.texture(&r, &mut Descriptor(1), 0, Shape::Cube).unwrap();
        assert_eq!((cube.key.width, cube.key.height, cube.key.layers), (1, 1, 6));
        assert_eq!(cube.sources, [0; 4]);
        let array = gpu.texture(&r, &mut Descriptor(1), 0, Shape::CubeLayers).unwrap();
        assert_eq!(array.key, cube.key);
        assert_eq!(gpu.textures.len(), 1);
        r[0x558] = 0;
        assert!(gpu.texture(&r, &mut Descriptor(1), 0, Shape::Volume).is_err());
        let real = gpu.texture(&r, &mut Descriptor(3), 0, Shape::Cube).unwrap();
        assert_eq!((real.key.at, real.key.width, real.key.layers), (0x1000, 8, 6));
    }

    #[test]
    fn primitives_become_lists() {
        let v = [0, 1, 2, 3];
        assert_eq!(assemble(5, &v, None).unwrap().1, [0, 1, 2, 2, 1, 3]);
        assert_eq!(assemble(6, &v, None).unwrap().1, [0, 1, 2, 0, 2, 3]);
        assert_eq!(assemble(7, &v, None).unwrap().1, [0, 1, 2, 0, 2, 3]);
        assert_eq!(assemble(2, &v, None).unwrap().1, [0, 1, 1, 2, 2, 3, 3, 0]);
        assert_eq!(assemble(3, &[0, 1, 9, 2, 3], Some(9)).unwrap().1, [0, 1, 2, 3]);
        assert_eq!(assemble(6, &[], None).unwrap().1, []);
    }

    #[test]
    fn alpha_blends_on_its_own() {
        let mut r = vec![0; 0xe00];
        // The second target, with its own settings: color as usual, and nothing becomes of alpha.
        (r[0x4d9], r[0x4b9]) = (1, 1);
        r[0x789..0x78f].copy_from_slice(&[1, 5, 6, 1, 1, 1]);
        let (color, alpha) = blend(&r, 1).unwrap().unwrap();
        assert_eq!(color, (Operation::Add, Factor::SourceAlpha, Factor::OneMinusSourceAlpha));
        assert_eq!(alpha, (Operation::Add, Factor::Zero, Factor::Zero));
        // Without an operation of its own, it goes with the color.
        r[0x78c] = 0;
        assert_eq!(blend(&r, 1).unwrap().unwrap().1, color);
        assert!(blend(&r, 0).unwrap().is_none());
    }

    #[test]
    fn attributes_unpack() {
        let one = 1f32.to_bits();
        let f = VertexFormat::new(0x0a, 2).unwrap();
        assert_eq!(f.unpack(&[255, 0, 255, 0], false, [0, 0, 0, one]), [one, 0, one, 0]);
        let f = VertexFormat::new(0x18, 1).unwrap();
        assert_eq!(f.unpack(&[0x7f, 0x81], false, [0, 0, 0, one]), [one, (-1f32).to_bits(), 0, one]);
        assert_eq!([0x3c00, 0xc000, 0x3555].map(half), [1.0, -2.0, 0.333_251_95]);
    }
}
