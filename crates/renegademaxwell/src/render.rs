// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/render.rs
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

//! What the 3D engine asks a renderer to do, free of the GPU's own encodings.

use std::any::Any;
use std::sync::Arc;

use crate::shader::Program;

/// A picture that stays with the host's GPU, and only means something to who made it and to who shows it.
pub type Image = Arc<dyn Any + Send + Sync>;

/// Draws with a host graphics interface. Work happens in order, but may be put off until its results are needed.
pub trait Renderer {
    fn clear(&mut self, clear: Clear);
    fn draw(&mut self, draw: Draw);
    /// Replaces what a texture holds.
    fn upload(&mut self, texture: TextureKey, data: &[u8]);
    /// Whether something was drawn on the surface at this address.
    fn has_target(&self, at: u64) -> bool;
    /// Guest memory was written by something other than draws.
    fn written(&mut self, at: u64, size: u64);
    /// The target at this address as it is now, and its size. Later draws do not change it.
    fn image(&mut self, at: u64) -> Option<(Image, [u32; 2])>;
    /// Fills `pixels` with the target at this address, as RGBA with 8 bits each. Returns its size.
    fn picture(&mut self, at: u64, pixels: &mut Vec<u8>) -> Option<(u32, u32)>;
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Format {
    Rgba8,
    Rgba8Srgb,
    Bgra8,
    Bgra8Srgb,
    Rgba16Float,
    Rgb10A2,
    R8,
    Rg8,
    /// Compressed in blocks of 4 by 4.
    Bc1,
    Bc2,
    Bc3,
}

impl Format {
    /// Bytes in a pixel, or in a block for compressed formats.
    pub fn bytes(self) -> u32 {
        match self {
            Format::R8 => 1,
            Format::Rg8 => 2,
            Format::Rgba16Float | Format::Bc1 => 8,
            Format::Bc2 | Format::Bc3 => 16,
            _ => 4,
        }
    }

    /// Pixels on a side of a block.
    pub fn block(self) -> u32 {
        if matches!(self, Format::Bc1 | Format::Bc2 | Format::Bc3) { 4 } else { 1 }
    }
}

/// Something to draw on, by its address in guest memory.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Target {
    pub at: u64,
    pub width: u32,
    pub height: u32,
    pub format: Format,
}

/// Left, top, width and height.
pub type Area = [u32; 4];

#[derive(Clone, Debug)]
pub struct Clear {
    /// Decides the size, also if only depth is cleared.
    pub target: Option<Target>,
    pub color: [f32; 4],
    /// Which components of the color to clear.
    pub mask: u32,
    /// Address and size of the depth buffer, and the value for it.
    pub depth: Option<(u64, [u32; 2], f32)>,
    /// The same for the stencil that is in the depth buffer.
    pub stencil: Option<(u64, [u32; 2], u8)>,
    pub area: Area,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextureKey {
    pub at: u64,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    /// How many sizes there are, each half of the one before.
    pub levels: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Wrap {
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Sampler {
    pub wrap: [Wrap; 2],
    pub linear_magnify: bool,
    pub linear_minify: bool,
    /// Whether to blend between sizes. `None` always takes the first one.
    pub linear_levels: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Topology {
    Points,
    Lines,
    Triangles,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Factor {
    Zero,
    One,
    Source,
    OneMinusSource,
    SourceAlpha,
    OneMinusSourceAlpha,
    Target,
    OneMinusTarget,
    TargetAlpha,
    OneMinusTargetAlpha,
    SourceAlphaSaturated,
    Constant,
    OneMinusConstant,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Operation {
    Add,
    Subtract,
    ReverseSubtract,
    Min,
    Max,
}

/// Operation and factors for source and target.
pub type BlendPart = (Operation, Factor, Factor);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Compare {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Cull {
    Front,
    Back,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Depth {
    pub at: u64,
    pub compare: Compare,
    pub write: bool,
    pub stencil: Option<Stencil>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum StencilOperation {
    Keep,
    Zero,
    Replace,
    Increment,
    Decrement,
    Invert,
    IncrementWrap,
    DecrementWrap,
}

/// How one side of triangles is tested, and what happens if the stencil fails, the depth fails, or neither.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StencilFace {
    pub compare: Compare,
    pub fail: StencilOperation,
    pub depth_fail: StencilOperation,
    pub pass: StencilOperation,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Stencil {
    pub front: StencilFace,
    pub back: StencilFace,
    pub read_mask: u8,
    pub write_mask: u8,
    pub reference: u8,
}

/// How a color target takes new colors.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ColorState {
    /// For color and alpha.
    pub blend: Option<(BlendPart, BlendPart)>,
    /// Which components to write.
    pub mask: u32,
}

/// The parts of a draw that a pipeline is made for.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct State {
    pub topology: Topology,
    /// One for each target of the draw.
    pub colors: Vec<ColorState>,
    pub cull: Option<Cull>,
    pub front_is_clockwise: bool,
}

pub struct Draw {
    pub program: Arc<Program>,
    pub state: State,
    /// By the number that shaders use. All have the same size.
    pub targets: Vec<Option<Target>>,
    /// Width and height of the targets and the depth buffer.
    pub size: [u32; 2],
    pub depth: Option<Depth>,
    pub area: Area,
    pub blend_constant: [f32; 4],
    /// Contents of binding 0 and of the constant buffers, in the order of the program's bindings.
    pub constants: Vec<Vec<u8>>,
    pub textures: Vec<(TextureKey, Sampler)>,
    /// 4 words for each attribute of the program, for each vertex.
    pub vertices: Vec<u8>,
    pub indices: Vec<u32>,
}
