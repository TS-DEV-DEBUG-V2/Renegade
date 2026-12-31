// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/narrow.rs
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

//! Targets that are wider than what programs see in them. Memory has whole blocks in each line, and targets are given as wide
//! as those, while textures of the same memory have their real width. Without this small ones would seem squeezed.

use super::*;

/// How many bytes of a line are in one block.
const BLOCK: u32 = 64;

/// The size of a texture that shows part of a surface as wide as `whole`, or `None` if it shows all of it.
pub(super) fn part([width, height]: [u32; 2], whole: [u32; 2], format: Format) -> Option<[u32; 2]> {
    let is_part = width <= whole[0] && height <= whole[1] && [width, height] != whole;
    let block = (BLOCK / format.bytes().max(1) as u32).max(1);
    (is_part && whole[0] - width < block && whole[1] - height < BLOCK).then_some([width, height])
}

/// Whether what was drawn on a target can be read in this format. Something else is there now if pixels have another size.
pub(crate) fn is_like(target: &Target, format: Format) -> bool {
    format.block() == 1 && target.format.bytes() == format.bytes()
}

/// Whether it can be one size of a texture, or one of its layers.
pub(crate) fn is_part_like(target: &Target, size: [u32; 2], format: Format) -> bool {
    let whole = [target.width, target.height];
    is_like(target, format) && (size == whole || part(size, whole, format).is_some())
}

impl GpuRenderer {
    /// The same picture in a new target that is a little narrower or wider than before.
    pub(super) fn carry_over(&mut self, old: Surface) {
        let Some(new) = self.targets.get(&old.target.at) else { return };
        let (a, b) = ([old.target.width, old.target.height], [new.target.width, new.target.height]);
        let format = new.target.format;
        let same = old.texture.format().remove_srgb_suffix() == new.texture.format().remove_srgb_suffix();
        if !same || part(a, b, format).or(part(b, a, format)).is_none() {
            return;
        }
        let ratio = |t: &wgpu::Texture, width: u32| t.width() as f32 / width as f32;
        let (from, to) = (old.texture, new.texture.clone());
        let larger = ratio(&to, b[0]);
        if ratio(&from, a[0]) != larger {
            return;
        }
        let side = |i: usize| ((a[i].min(b[i]) as f32 * larger) as u32).max(1);
        let size = extent(side(0), side(1));
        self.record(|_, encoder| {
            encoder.copy_texture_to_texture(from.as_image_copy(), to.as_image_copy(), size);
        });
    }
}

#[test]
fn other_pictures_are_no_parts() {
    let target = |width, height, format| Target { at: 0, width, height, format };
    assert!(is_part_like(&target(280, 168, Format::R8), [280, 168], Format::R8));
    assert!(!is_part_like(&target(384, 216, Format::Rgba16Float), [280, 168], Format::R8));
    assert!(!is_part_like(&target(320, 180, Format::R8), [140, 84], Format::R8));
    assert!(is_like(&target(8, 8, Format::Rgba8Srgb), Format::Rgba8) && !is_like(&target(8, 8, Format::Rgba8), Format::R8));
}

#[test]
fn small_differences_are_parts() {
    let f = Format::Rg11B10Float;
    assert_eq!(part([120, 67], [128, 67], f), Some([120, 67]));
    assert_eq!(part([7, 4], [16, 4], f), Some([7, 4]));
    assert_eq!(part([128, 67], [128, 67], f), None);
    assert_eq!(part([64, 67], [128, 67], f), None, "another picture");
    assert_eq!(part([129, 67], [128, 67], f), None);
}
