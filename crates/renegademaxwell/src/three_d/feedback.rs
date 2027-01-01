// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/feedback.rs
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

//! Draws whose points go to memory instead of, or as well as, to the screen, see `shader::feedback`.

use super::*;
use shader::{Recorded, FEEDBACK_GROUP, FEEDBACK_HEADER};

const BUFFERS: usize = 4;
/// Whether points are recorded.
const ENABLED: usize = 0x1d1;
/// Whether anything is drawn.
const DRAWS: usize = 0xdf;
/// For each buffer: whether it is there, its address (2), its size, and where to start.
const PLACES: usize = 0xe0;
/// For each buffer: the stream, how many words of a point, and the bytes from one point to the next.
const SHAPES: usize = 0x1c0;
/// For each buffer 128 bytes, the numbers of the words.
const WORDS: usize = 0xa00;

pub type Filled = [u32; BUFFERS];

#[derive(Default)]
pub(super) struct Feedback {
    /// How far each buffer is filled, in bytes. Draws go on where the last one ended.
    pub(super) filled: Filled,
    programs: HashMap<(usize, Purpose, Vec<Recorded>), Arc<Program>>,
}

/// Whether a report, such as those of counters, is about how far a buffer is filled.
pub fn is_report(value: u32) -> bool {
    const REPORT_ONLY: u32 = 2;
    value & 3 == REPORT_ONLY && value >> 23 & 0x1f == 0x1a
}

pub(super) fn is_on(r: &Registers) -> bool {
    r[ENABLED] & 1 != 0
}

/// Whether recorded points are drawn too.
pub(super) fn draws(r: &Registers) -> bool {
    r[DRAWS] & 1 != 0
}

impl ThreeD {
    /// A register about one of the buffers was set, so that it starts again.
    pub fn restart_feedback(&mut self, r: &Registers, method: usize) {
        let index = (method - PLACES) / 8;
        self.feedback.filled[index] = r[PLACES + index * 8 + 4];
    }

    /// Writes how many bytes a buffer has, as one word or with the time.
    pub fn report_feedback(&mut self, r: &Registers, host: &mut dyn Host, value: u32) {
        let filled = self.feedback.filled[(value >> 5 & 3) as usize];
        let mut data = [0; 16];
        data[..4].copy_from_slice(&filled.to_le_bytes());
        data[8..].copy_from_slice(&host.time().to_le_bytes());
        let (at, size) = (address(r, 0x6c0), if value >> 28 & 1 != 0 { 4 } else { 16 });
        self.settle_for(host, [(at, size as u64)]);
        host.write(at, &data[..size]);
    }

    /// Records the points of a draw, which come in the order of `list`.
    pub(super) fn record(
        &mut self, r: &Registers, host: &mut dyn Host, vertex: &(usize, Rc<Shader>), list: &Arc<meshes::List>, indexed: bool,
    ) -> Result<(), String> {
        let used: Vec<usize> = (0..BUFFERS).filter(|i| r[PLACES + i * 8] & 1 != 0 && r[SHAPES + i * 4 + 2] >= 4).collect();
        let shape = |&i: &usize| {
            let count = (r[SHAPES + i * 4 + 1] as usize).min(128);
            let words = (0..count).map(|k| (r[WORDS + i * 32 + k / 4] >> (k % 4 * 8)) as u8).collect();
            Recorded { stride: r[SHAPES + i * 4 + 2] / 4, words }
        };
        let shapes: Vec<Recorded> = used.iter().map(shape).collect();
        if shapes.is_empty() {
            return Ok(());
        }
        let (first, last, count) = (list.first, list.last, list.indices.len() as u32 / 4);
        if last - first >= MOST_VERTICES {
            return Err("too many vertices".into());
        }
        let base = if indexed { r[0x50d] } else { 0 };
        let numbers = first.wrapping_add(base)..last.wrapping_add(base).wrapping_add(1);
        let points = self.points(r, host, vertex.1.known_attributes(), &numbers, false);
        // No program can read and write the same buffer.
        let place_of = |&i: &usize| host.locate(address(r, PLACES + i * 8 + 1));
        let is_shared = used.iter().filter_map(place_of).any(|at| points.places.iter().any(|p| p.0.at == at));
        let points = if is_shared || vertex.1.uses_storage().1 {
            self.settle(host);
            points::Points::default()
        } else {
            points
        };
        let stages = [(Stage::Vertex, &*vertex.1)];
        let mut found = Vec::new();
        for texture in &vertex.1.textures {
            let handle = self.handle(r, host, Stage::Vertex, texture.handle);
            found.push(self.texture(r, host, handle, texture.shape)?);
        }
        let images = self.images(r, host, Stage::Vertex, &vertex.1)?;
        let purpose = Purpose {
            textures: found.iter().map(|f| f.kind).collect(),
            images: images.iter().map(|i| i.format).collect(),
            points: points.all.clone(),
            ..Default::default()
        };
        let program = self.feedback.programs.entry((vertex.0, purpose, shapes.clone()));
        let program = program.or_insert_with_key(|key| {
            let origin = shader::Origin::draw(self.origins.of(&[(Stage::Vertex, vertex.0)]), 0, None, key.1.clone());
            origins::known(shader::link_feedback(&vertex.1, &key.1, &key.2), shader::Origin { recorded: Some(key.2.clone()), ..origin })
        });
        let program = program.clone();

        // The first instance is only for attributes. Programs that want it in this number add it themselves.
        let ids = [numbers.start, self.instance];
        let attributes = points.others(vertex.1.known_attributes());
        let instance = [self.instance, r[0x50e]];
        // Those that are the same for all points depend on the instance.
        let is_instanced = |&a: &u32| r[0x620 + (r[0x458 + a as usize] & 0x1f) as usize] & 1 != 0;
        let vertices = match attributes.iter().any(is_instanced) {
            true => Arc::new(fetch(r, host, &attributes, numbers, instance)?.into()),
            false => self.vertices(r, host, &attributes, numbers, instance)?,
        };

        let mut own = setup(r, [1, 1], ids, 0);
        let constants = self.constants_for(host, &program);
        for source in found.iter().flat_map(|f| f.sources) {
            own.extend_from_slice(&source.to_le_bytes());
        }
        let mut storage = self.storage(host, &stages, &mut own);
        points.add(&mut storage, &mut own);

        let mut header = [0u32; FEEDBACK_HEADER];
        header[0] = count;
        used.iter().enumerate().for_each(|(k, &i)| header[1 + k] = self.feedback.filled[i] / 4);
        let input = self.inputs.get(header, list, &vertices);
        storage.push(Storage { at: 0, size: input.len() as u32, data: None, kept: Some(input), parts: Vec::new(), patch: None });
        let mut written = Vec::new();
        for (&i, shape) in used.iter().zip(&shapes) {
            let (at, size) = (address(r, PLACES + i * 8 + 1), r[PLACES + i * 8 + 3] & !3);
            let place = host.locate(at).filter(|_| at % 4 == 0 && size != 0).ok_or("no place for its points")?;
            let more = count.saturating_mul(shape.stride * 4);
            let is_all = self.feedback.filled[i] == 0 && more >= size && shape.words.len() as u32 >= shape.stride;
            let buffer = match is_all {
                true => self.buffer_to_fill(host, at, place, size),
                false => self.buffer(host, at, place, size, true),
            };
            storage.push(buffer.ok_or("no memory for its points")?);
            written.push((place, (size, at)));
            self.feedback.filled[i] = self.feedback.filled[i].saturating_add(more).min(size);
        }
        let textures = found.iter().map(|f| (f.key, f.sampler)).collect();
        let groups = [count.div_ceil(FEEDBACK_GROUP), 1, 1];
        if let Some(renderer) = host.renderer() {
            renderer.compute(Job { program, groups, setup: own, constants, textures, storage, images });
        }
        self.wrote(&stages);
        self.wrote_to(written);
        Ok(())
    }
}
