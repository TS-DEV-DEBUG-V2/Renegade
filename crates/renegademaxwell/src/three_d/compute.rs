// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/three_d/compute.rs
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

//! Compute jobs. Everything about one is in a description in memory, and the rest works like in the 3D engine.

use super::*;

impl ThreeD {
    /// Runs the job whose description is at an address. The registers are those of the compute engine.
    pub fn launch(&mut self, r: &Registers, host: &mut dyn Host) {
        if host.renderer().is_none() {
            return;
        }
        if let Err(what) = self.try_launch(r, host) {
            self.report(format!("a compute job with {what}"));
        }
    }

    /// The textures that a shader writes to.
    pub(super) fn images(&mut self, r: &Registers, host: &mut dyn Host, stage: Stage, shader: &Shader) -> Result<Vec<TextureKey>, String> {
        let mut images = Vec::new();
        for image in &shader.images {
            let handle = self.handle(r, host, stage, image.handle);
            let Found { key, .. } = self.texture(r, host, handle, image.shape)?;
            if !shader::is_image(key.format) {
                return Err(format!("an image of format {:?}", key.format));
            }
            // Images are always one size of a texture.
            images.push(TextureKey { levels: 1, ..key });
        }
        Ok(images)
    }

    fn try_launch(&mut self, r: &Registers, host: &mut dyn Host) -> Result<(), String> {
        let mut data = [0; 256];
        self.settle_for(host, [((r[0xad] as u64) << 8, data.len() as u64)]);
        if !host.read((r[0xad] as u64) << 8, &mut data) {
            return Err("no description".into());
        }
        let word = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
        let groups = [word(12) & 0x7fff_ffff, halves(word(13)).0, halves(word(13)).1];
        if groups.contains(&0) {
            return Ok(());
        }
        let group = shader::Group {
            size: [halves(word(18)).1, halves(word(19)).0, halves(word(19)).1],
            shared: word(17) & 0x3_ffff,
        };
        for i in 0..8 {
            let (low, high) = (word(29 + i * 2), word(30 + i * 2));
            let is_there = word(20) >> i & 1 != 0;
            let buffer = (((high & 0xff) as u64) << 32 | low as u64, high >> 15);
            self.constants[5][i] = if is_there { buffer } else { (0, 0) };
        }
        let constants = self.constants[5];
        self.settle_for(host, constants.iter().map(|&(at, size)| (at, size as u64)));
        let shader = self.shader_at(host, Stage::Compute, address(r, 0x582).wrapping_add(word(8) as u64))?;
        let stages = [(Stage::Compute, &*shader.1)];

        let mut found = Vec::new();
        for texture in &shader.1.textures {
            let handle = self.handle(r, host, Stage::Compute, texture.handle);
            found.push(self.texture(r, host, handle, texture.shape)?);
        }
        let images = self.images(r, host, Stage::Compute, &shader.1)?;
        let purpose = Purpose {
            textures: found.iter().map(|f| f.kind).collect(),
            images: images.iter().map(|i| i.format).collect(),
            ..Default::default()
        };
        let program = self.compute_programs.entry((shader.0, purpose, group));
        let program = program.or_insert_with_key(|key| Arc::new(shader::link_compute(&shader.1, &key.1, group))).clone();

        let mut constants = vec![vec![0; 48]];
        for binding in &program.bindings {
            if let Binding::Constants { stage, buffer, size } = *binding {
                constants.push(self.read_constants(host, stage, buffer, 0, size as usize));
            }
        }
        for source in found.iter().flat_map(|f| f.sources) {
            constants[0].extend_from_slice(&source.to_le_bytes());
        }
        let storage = self.storage(host, &stages, &mut constants[0]);
        let textures = found.iter().map(|f| (f.key, f.sampler)).collect();
        if let Some(renderer) = host.renderer() {
            renderer.compute(Job { program, groups, constants, textures, storage, images });
        }
        self.wrote(&stages);
        Ok(())
    }
}
