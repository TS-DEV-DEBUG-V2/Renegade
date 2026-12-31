// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/colors.rs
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

//! The user's own colors for pictures, see `colors.wgsl`.

use wgpu::util::DeviceExt;

/// Brightness, contrast and saturation in percent, with 100 as what the program wants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Colors {
    pub brightness: u32,
    pub contrast: u32,
    pub saturation: u32,
}

impl Default for Colors {
    fn default() -> Colors {
        Colors { brightness: 100, contrast: 100, saturation: 100 }
    }
}

impl Colors {
    /// For shaders.
    fn values(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        for (to, percent) in bytes.chunks_mut(4).zip([self.brightness, self.contrast, self.saturation, 100]) {
            to.copy_from_slice(&(percent.min(200) as f32 / 100.0).to_le_bytes());
        }
        bytes
    }

    pub(crate) fn buffer(self, device: &wgpu::Device) -> wgpu::Buffer {
        let usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("colors"), contents: &self.values(), usage })
    }

    /// Changes what is in a buffer.
    pub(crate) fn write(self, queue: &wgpu::Queue, buffer: &wgpu::Buffer) {
        queue.write_buffer(buffer, 0, &self.values());
    }
}
