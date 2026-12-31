// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/layouts.rs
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

//! What a program gets bound, read from its text. The host could find that out on its own, but then every draw would need
//! a group of its own: only with a layout that says so can a group be used again with constants from somewhere else.

use renegademaxwell::shader::{Binding, Program};
use wgpu::{BindingType, BufferBindingType, SamplerBindingType, TextureSampleType, TextureViewDimension};

/// What a program gets bound.
#[derive(Clone)]
pub(super) struct Layouts {
    pub group: wgpu::BindGroupLayout,
    /// Whether the constants can be somewhere else for each draw with the same group. Hosts only allow that for some.
    pub has_places: bool,
    /// For the second group. `None` if there are no samplers.
    pub samplers: Option<wgpu::BindGroupLayout>,
}

/// The layouts for draws or jobs with this program, which these stages see. `None` if the host has to find out, as it cannot be put this way.
pub(super) fn layout(device: &wgpu::Device, program: &Program, visibility: wgpu::ShaderStages) -> Option<Layouts> {
    let all = types(&program.wgsl, visibility == wgpu::ShaderStages::COMPUTE)?;
    let (mut types, samplers): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, t)| !matches!(t, BindingType::Sampler(_)));
    // The numbers from 0 are for the setup and what the program lists. If its text has others, nobody would bind them.
    let has_two = |b: &&Binding| matches!(b, Binding::Texture { sampler: Some(_), .. });
    let is_listed = |types: &[(u32, BindingType)], count| types.len() == count && types.iter().zip(0..).all(|((number, _), i)| *number == i);
    if !is_listed(&types, 1 + program.bindings.len()) || !is_listed(&samplers, program.bindings.iter().filter(has_two).count()) {
        return None;
    }
    let limits = device.limits();
    let count = |is: fn(&BindingType) -> bool| types.iter().filter(|(_, t)| is(t)).count() as u32;
    let is_uniform = |t: &BindingType| matches!(t, BindingType::Buffer { ty: BufferBindingType::Uniform, .. });
    let has_places = count(is_uniform) <= limits.max_dynamic_uniform_buffers_per_pipeline_layout;
    let fits = count(is_uniform) <= limits.max_uniform_buffers_per_shader_stage
        && count(|t| matches!(t, BindingType::Texture { .. })) <= limits.max_sampled_textures_per_shader_stage
        && samplers.len() as u32 <= limits.max_samplers_per_shader_stage
        && count(|t| matches!(t, BindingType::Buffer { ty: BufferBindingType::Storage { .. }, .. }))
            <= limits.max_storage_buffers_per_shader_stage;
    if !fits {
        return None;
    }
    for (_, ty) in &mut types {
        if let BindingType::Buffer { has_dynamic_offset, .. } = ty {
            *has_dynamic_offset &= has_places;
        }
    }
    let make = |types: Vec<(u32, BindingType)>, visibility| {
        let entry = |(binding, ty)| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let entries: Vec<_> = types.into_iter().map(entry).collect();
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("guest"), entries: &entries })
    };
    // Any stage may see samplers, so that all programs with as many of them can have the same groups.
    let samplers = (!samplers.is_empty()).then(|| make(samplers, wgpu::ShaderStages::all()));
    Some(Layouts { group: make(types, visibility), has_places, samplers })
}

pub(super) fn pipeline(device: &wgpu::Device, layouts: &Layouts) -> wgpu::PipelineLayout {
    let all: Vec<_> = [&layouts.group].into_iter().chain(&layouts.samplers).collect();
    let description =
        wgpu::PipelineLayoutDescriptor { label: Some("guest"), bind_group_layouts: &all, push_constant_ranges: &[] };
    device.create_pipeline_layout(&description)
}

/// The bindings of a program with their numbers. Those of samplers are in another group. `None` if there are some that this does not know, or that it changes
/// even though it may not.
fn types(wgsl: &str, may_change: bool) -> Option<Vec<(u32, BindingType)>> {
    let groups = ["@group(0) @binding(", "@group(1) @binding("];
    let declared = wgsl.lines().filter_map(|line| groups.iter().find_map(|start| line.strip_prefix(start)));
    let all: Vec<(u32, &str)> = declared
        .map(|rest| {
            let (number, rest) = rest.split_once(") ")?;
            Some((number.parse().ok()?, rest.strip_suffix(';')?))
        })
        .collect::<Option<_>>()?;
    let buffer = |ty, has_dynamic_offset| BindingType::Buffer { ty, has_dynamic_offset, min_binding_size: None };
    (0..all.len())
        .map(|i| {
            let (number, text) = all[i];
            let name = text.rsplit_once(": ")?.1;
            let ty = if text.starts_with("var<uniform>") {
                buffer(BufferBindingType::Uniform, true)
            } else if text.starts_with("var<storage, read>") {
                buffer(BufferBindingType::Storage { read_only: true }, false)
            } else if text.starts_with("var<storage, read_write>") && may_change {
                buffer(BufferBindingType::Storage { read_only: false }, false)
            } else if text.starts_with("var<") {
                return None;
            } else if name == "sampler" {
                BindingType::Sampler(SamplerBindingType::Filtering)
            } else if name == "sampler_comparison" {
                BindingType::Sampler(SamplerBindingType::Comparison)
            } else {
                // A sampler always follows its texture.
                let filterable = all.get(i + 1).is_some_and(|(_, next)| next.ends_with(": sampler"));
                texture(name, filterable)?
            };
            Some((number, ty))
        })
        .collect()
}

fn texture(name: &str, filterable: bool) -> Option<BindingType> {
    let (dimension, sample_type) = match name.strip_prefix("texture_depth_") {
        Some(dimension) => (dimension, TextureSampleType::Depth),
        None => {
            let (dimension, kind) = name.strip_prefix("texture_")?.strip_suffix('>')?.split_once('<')?;
            let kind = match kind {
                "f32" => TextureSampleType::Float { filterable },
                "i32" => TextureSampleType::Sint,
                "u32" => TextureSampleType::Uint,
                _ => return None,
            };
            (dimension, kind)
        }
    };
    let view_dimension = match dimension {
        "2d" => TextureViewDimension::D2,
        "2d_array" => TextureViewDimension::D2Array,
        "cube" => TextureViewDimension::Cube,
        "cube_array" => TextureViewDimension::CubeArray,
        "3d" => TextureViewDimension::D3,
        _ => return None,
    };
    Some(BindingType::Texture { sample_type, view_dimension, multisampled: false })
}

#[test]
fn bindings_are_read_from_programs() {
    let text = "@group(0) @binding(0) var<uniform> u: Setup;
@group(0) @binding(1) var vt0: texture_cube<f32>;
@group(1) @binding(0) var vs0: sampler;
@group(0) @binding(2) var ft0: texture_2d<f32>;
@group(0) @binding(3) var<storage, read> g: array<u32>;";
    let types = types(text, false).unwrap();
    assert_eq!(types.iter().map(|t| t.0).collect::<Vec<_>>(), [0, 1, 0, 2, 3]);
    let filterable = |i: usize| match types[i].1 {
        BindingType::Texture { sample_type: TextureSampleType::Float { filterable }, .. } => filterable,
        _ => panic!("{:?}", types[i]),
    };
    assert_eq!([filterable(1), filterable(3)], [true, false]);
    let changes = "@group(0) @binding(0) var<storage, read_write> g: array<u32>;";
    assert!(super::layouts::types(changes, false).is_none() && super::layouts::types(changes, true).is_some());
}
