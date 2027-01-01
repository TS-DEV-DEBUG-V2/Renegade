// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/handing.rs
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

//! Finished pictures on their way to the screen. The thread that gives work to the host hands them on, so the renderer can
//! start with the next picture at once.

use super::*;

/// Pictures that are kept, to be used again.
const KEPT: usize = 4;

impl GpuRenderer {
    /// Finishes a picture, and tells `then` once it can be shown, as whoever shows it must not be earlier than the host's work
    /// on it. It gets nothing if there is no picture.
    pub(crate) fn image_then(&mut self, at: u64, then: impl FnOnce(Option<Image>) + Send + 'static) {
        let Some(target) = self.screen(at) else { return then(None) };
        self.flush();
        self.groups.next_picture();
        self.copies.next_picture();
        self.patience.next_picture();
        let texture = self.targets[&at].texture.clone();
        let image = self.free_image(&texture);
        let to = image.clone();
        self.step(1, move |encoder| encoder.copy_texture_to_texture(texture.as_image_copy(), to.as_image_copy(), texture.size()));
        self.finish_view(&image, [target.width, target.height]);
        self.images.truncate(KEPT - 1);
        self.images.insert(0, image.clone());
        self.sending.picture = Some(Box::new(move || then(Some(image))));
        self.send();
    }

    /// A texture for a picture, if possible one that nobody shows any more.
    fn free_image(&mut self, texture: &wgpu::Texture) -> Arc<wgpu::Texture> {
        let format = texture.format().remove_srgb_suffix();
        let usage = views::picture_usage()
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC;
        let is_free = |i: &Arc<wgpu::Texture>| {
            Arc::strong_count(i) == 1 && i.size() == texture.size() && i.format() == format && i.usage() == usage
        };
        if let Some(i) = self.images.iter().position(is_free) {
            return self.images.remove(i);
        }
        Arc::new(self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image"),
            size: texture.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        }))
    }
}
