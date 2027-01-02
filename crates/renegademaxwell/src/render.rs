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

use serde::{Deserialize, Serialize};
use std::any::Any;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use crate::shader::Program;

mod jobs;
mod kept;
pub use jobs::{Contents, Job, Patch, Storage};
pub use kept::{numbers, Kept, Shared};

/// A picture that stays with the host's GPU, and only means something to who made it and to who shows it.
pub type Image = Arc<dyn Any + Send + Sync>;

/// Draws with a host graphics interface. Work happens in order, but may be put off until its results are needed.
pub trait Renderer {
    fn clear(&mut self, clear: Clear);
    fn draw(&mut self, draw: Draw);
    fn compute(&mut self, job: Job);
    /// What storage buffers hold now, once all jobs are done, by address and size.
    fn storage(&mut self, buffers: &[(u64, u32)]) -> Vec<Option<Vec<u8>>>;
    /// The same without waiting: the answer comes once the host is done. `None` if it cannot do that.
    fn storage_later(&mut self, _buffers: &[(u64, u32)]) -> Option<Receiver<Vec<Option<Vec<u8>>>>> {
        None
    }
    /// Somebody waits for answers now.
    fn hurry(&mut self) {}
    /// Looks whether results are there, without waiting for them. `false` if they only come with `hurry`.
    fn look(&mut self) -> bool {
        false
    }
    /// Whether it can tell which draws were seen.
    fn can_count(&self) -> bool {
        false
    }
    /// No more draws of this group will come.
    fn end_count(&mut self, _group: u64) {}
    /// Whether anything of a group that ended could be seen. `None` if that is not known yet, and it is only told once.
    fn is_seen(&mut self, _group: u64) -> Option<bool> {
        None
    }
    /// Replaces what a texture holds.
    fn upload(&mut self, texture: TextureKey, data: &[u8]);
    /// Makes a surface that starts with these pixels, which are in lines. Whatever was there is gone.
    fn start(&mut self, _target: Target, _pixels: Vec<u8>) {}
    /// Whether something was drawn on the surface at this address.
    fn has_target(&self, at: u64) -> bool;
    /// What was drawn on the surface at this address, which may also be a depth buffer.
    fn surface(&self, at: u64) -> Option<Kind>;
    /// Whether the surface at an address can be a texture of this size and format. Programs use memory again, and then what
    /// was drawn there before has nothing to do with it.
    fn can_be(&self, _at: u64, _size: [u32; 2], _format: Format) -> bool {
        true
    }
    /// The same for one size or layer of a texture, which programs draw on exactly as large as it is.
    fn can_be_part(&self, _at: u64, _size: [u32; 2], _format: Format) -> bool {
        true
    }
    /// Whether any surface in a range was drawn on.
    fn has_surfaces(&self, at: u64, size: u64) -> bool;
    /// A number that goes up with everything that is drawn.
    fn time(&self) -> u64 {
        0
    }
    /// Whether certainly nothing was drawn in a range after a time, and no surface came or went there.
    fn is_still(&self, _at: u64, _size: u64, _time: u64) -> bool {
        false
    }
    /// Puts surfaces that were drawn on into a texture that has them as parts.
    fn compose(&mut self, texture: TextureKey, parts: &[Part]);
    /// Guest memory was written by something other than draws.
    fn written(&mut self, at: u64, size: u64);
    /// The target at this address as it is now, and its size. Later draws do not change it.
    fn image(&mut self, at: u64) -> Option<(Image, [u32; 2])>;
    /// What was drawn on the surface at this address, for copies that go to memory. Only colors.
    fn contents(&mut self, _at: u64) -> Option<Contents> {
        None
    }
    /// Fills `pixels` with the target at this address, as RGBA with 8 bits each. Returns its size.
    fn picture(&mut self, at: u64, pixels: &mut Vec<u8>) -> Option<(u32, u32)>;
}

/// What shaders get out of a texture, or put into a target.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Kind {
    Float,
    Depth,
    Sint,
    Uint,
}

/// How a shader looks at a texture.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Shape {
    Flat,
    Layers,
    Cube,
    CubeLayers,
    Volume,
}

impl Shape {
    pub fn has_layers(self) -> bool {
        matches!(self, Shape::Layers | Shape::CubeLayers)
    }

    pub fn is_cube(self) -> bool {
        matches!(self, Shape::Cube | Shape::CubeLayers)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Format {
    Rgba8,
    Rgba8Srgb,
    Rgba8Snorm,
    Rgba8Uint,
    Rgba8Sint,
    Bgra8,
    Bgra8Srgb,
    Rgb10A2,
    Rgb10A2Uint,
    Rg11B10Float,
    Rgb9E5,
    R8,
    R8Snorm,
    R8Uint,
    R8Sint,
    Rg8,
    Rg8Snorm,
    Rg8Uint,
    Rg8Sint,
    R16,
    R16Snorm,
    R16Uint,
    R16Sint,
    R16Float,
    Rg16,
    Rg16Snorm,
    Rg16Uint,
    Rg16Sint,
    Rg16Float,
    Rgba16,
    Rgba16Snorm,
    Rgba16Uint,
    Rgba16Sint,
    Rgba16Float,
    R32Uint,
    R32Sint,
    R32Float,
    Rg32Uint,
    Rg32Sint,
    Rg32Float,
    Rgba32Uint,
    Rgba32Sint,
    Rgba32Float,
    /// Compressed in blocks of 4 by 4.
    Bc1,
    Bc1Srgb,
    Bc2,
    Bc2Srgb,
    Bc3,
    Bc3Srgb,
    Bc4,
    Bc4Snorm,
    Bc5,
    Bc5Snorm,
    Bc6,
    Bc6Signed,
    Bc7,
    Bc7Srgb,
    /// Depth and maybe a stencil, which only draws can make.
    Depth,
    /// The stencil of a depth buffer, as whole numbers.
    Stencil,
}

impl Format {
    /// Bytes in a pixel, or in a block for compressed formats.
    pub fn bytes(self) -> u32 {
        use Format::*;
        match self {
            Stencil | R8 | R8Snorm | R8Uint | R8Sint => 1,
            Rg8 | Rg8Snorm | Rg8Uint | Rg8Sint | R16 | R16Snorm | R16Uint | R16Sint | R16Float => 2,
            Rgba16 | Rgba16Snorm | Rgba16Uint | Rgba16Sint | Rgba16Float | Rg32Uint | Rg32Sint | Rg32Float => 8,
            Bc1 | Bc1Srgb | Bc4 | Bc4Snorm => 8,
            Rgba32Uint | Rgba32Sint | Rgba32Float => 16,
            _ if self.block() == 4 => 16,
            _ => 4,
        }
    }

    /// Whether pixels like these can be what is in a depth buffer. Others come from memory that was a depth buffer before.
    pub fn can_be_depth(self) -> bool {
        self.block() == 1 && matches!(self.bytes(), 2 | 4)
    }

    /// Pixels on a side of a block.
    pub fn block(self) -> u32 {
        use Format::*;
        let compressed = matches!(
            self,
            Bc1 | Bc1Srgb | Bc2 | Bc2Srgb | Bc3 | Bc3Srgb | Bc4 | Bc4Snorm | Bc5 | Bc5Snorm | Bc6 | Bc6Signed | Bc7 | Bc7Srgb
        );
        if compressed { 4 } else { 1 }
    }

    pub fn kind(self) -> Kind {
        use Format::*;
        match self {
            Depth => Kind::Depth,
            Stencil | Rgba8Uint | Rgb10A2Uint | R8Uint | Rg8Uint | R16Uint | Rg16Uint | Rgba16Uint | R32Uint | Rg32Uint | Rgba32Uint => {
                Kind::Uint
            }
            Rgba8Sint | R8Sint | Rg8Sint | R16Sint | Rg16Sint | Rgba16Sint | R32Sint | Rg32Sint | Rgba32Sint => Kind::Sint,
            _ => Kind::Float,
        }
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
    /// How many layers, or how deep it is.
    pub layers: u32,
    pub is_volume: bool,
}

/// A surface that is one layer and size of a texture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Part {
    pub at: u64,
    pub level: u32,
    pub layer: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Wrap {
    Repeat,
    Mirror,
    Clamp,
    /// Beyond the edge there is only one color.
    Border,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Border {
    Transparent,
    Black,
    White,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Sampler {
    pub wrap: [Wrap; 3],
    pub border: Border,
    pub linear_magnify: bool,
    pub linear_minify: bool,
    /// Whether to blend between sizes. `None` always takes the first one.
    pub linear_levels: Option<bool>,
    /// The smallest and largest level, in parts of 256.
    pub levels: [u16; 2],
    /// For shaders that compare depths.
    pub compare: Compare,
    pub anisotropy: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Topology {
    Points,
    Lines,
    Triangles,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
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

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Operation {
    Add,
    Subtract,
    ReverseSubtract,
    Min,
    Max,
}

/// Operation and factors for source and target.
pub type BlendPart = (Operation, Factor, Factor);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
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

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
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

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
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
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct StencilFace {
    pub compare: Compare,
    pub fail: StencilOperation,
    pub depth_fail: StencilOperation,
    pub pass: StencilOperation,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Stencil {
    pub front: StencilFace,
    pub back: StencilFace,
    pub read_mask: u8,
    pub write_mask: u8,
    pub reference: u8,
}

/// How a color target takes new colors.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct ColorState {
    /// For color and alpha.
    pub blend: Option<(BlendPart, BlendPart)>,
    /// Which components to write.
    pub mask: u32,
}

/// The parts of a draw that a pipeline is made for.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct State {
    pub topology: Topology,
    /// One for each target of the draw.
    pub colors: Vec<ColorState>,
    pub cull: Option<Cull>,
    pub front_is_clockwise: bool,
    pub bias: Option<Bias>,
}

/// What is added to the depth of triangles, so that they do not cover each other by accident. The last two are floats.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Bias {
    pub constant: i32,
    pub slope: u32,
    pub most: u32,
}

#[derive(Clone)]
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
    /// Contents of binding 0.
    pub setup: Vec<u8>,
    /// Contents of the constant buffers, in the order of the program's bindings.
    pub constants: Vec<Arc<Kept>>,
    pub textures: Vec<(TextureKey, Sampler)>,
    pub storage: Vec<Storage>,
    /// Textures that the program writes to.
    pub images: Vec<TextureKey>,
    /// 4 words for each attribute of the program, for each vertex.
    pub vertices: Arc<Kept>,
    /// Which attributes are new for each instance instead, 1 bit for each in the order of the program.
    pub instanced: u32,
    /// The same for those, for each instance.
    pub rows: Vec<u8>,
    pub instances: u32,
    /// The buffer that has their number instead, and the byte where it is.
    pub counted: Option<(Storage, u64)>,
    /// 1 word for each.
    pub indices: Arc<Kept>,
    /// Draws that are counted together, or 0 if nobody asks.
    pub group: u64,
}
