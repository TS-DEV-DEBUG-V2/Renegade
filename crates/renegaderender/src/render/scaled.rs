// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/scaled.rs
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

//! Drawing with more or fewer pixels than the program asks for. Surfaces that have the shape of a screen are larger here than
//! it thinks, and shaders are told how much. What compute programs write stays as it is, as they count their pixels.
//! A new choice counts at once: whatever is drawn on next gets its new size, with the picture that it had.

use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

static RESOLUTION: AtomicU32 = AtomicU32::new(100);

/// How many pixels there are in each direction, in percent of what programs ask for.
pub fn set_resolution(percent: u32) {
    const LEAST: u32 = 25;
    const MOST: u32 = 800;
    let percent = percent.clamp(LEAST, MOST);
    if RESOLUTION.swap(percent, Ordering::Relaxed) != percent {
        renegadelog::info!(Gpu, "The internal resolution is now {}x", percent as f32 / 100.0);
    }
}

/// How large a surface of this size is here. Shadows, tables of colors and small pictures are not made for a screen.
fn grown([width, height]: [u32; 2], percent: u32, most: u32) -> [u32; 2] {
    let is_screen = width >= 400 && height >= 200 && width * 10 >= height * 12 && width * 10 <= height * 26;
    let percent = percent.min(most * 100 / width.max(height).max(1));
    if !is_screen {
        return [width, height];
    }
    [width, height].map(|side| (side * percent / 100).max(1))
}

const DRAW: &str = "
@vertex fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}
@group(0) @binding(0) var<uniform> size: vec4f;
";

/// What draws one surface on another of a different size.
#[derive(Default)]
pub(super) struct Resizer {
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    sampler: Option<wgpu::Sampler>,
    /// Whether anything ever had another size than the program thinks.
    pub is_used: bool,
}

fn is_smooth(device: &wgpu::Device, format: wgpu::TextureFormat) -> bool {
    format.sample_type(None, Some(device.features())) == Some(wgpu::TextureSampleType::Float { filterable: true })
}

fn resizing(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let number = match format.sample_type(Some(wgpu::TextureAspect::DepthOnly), None).or(format.sample_type(None, None)) {
        Some(wgpu::TextureSampleType::Sint) => "i32",
        Some(wgpu::TextureSampleType::Uint) => "u32",
        _ => "f32",
    };
    let is_depth = format.has_depth_aspect();
    let text = if is_depth {
        "@group(0) @binding(1) var source: texture_depth_2d;
@fragment fn fragment(@builtin(position) at: vec4f) -> @builtin(frag_depth) f32 {
    return textureLoad(source, vec2i(at.xy * size.xy), 0);
}"
        .to_string()
    } else if is_smooth(device, format) {
        "@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var mixes: sampler;
@fragment fn fragment(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return textureSampleLevel(source, mixes, at.xy * size.zw, 0.0);
}"
        .to_string()
    } else {
        format!(
            "@group(0) @binding(1) var source: texture_2d<{number}>;
@fragment fn fragment(@builtin(position) at: vec4f) -> @location(0) vec4<{number}> {{
    return textureLoad(source, vec2i(at.xy * size.xy), 0);
}}"
        )
    };
    let source = wgpu::ShaderSource::Wgsl(format!("{DRAW}{text}").into());
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("resize"), source });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("resize"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: is_depth.then(|| wgpu::DepthStencilState {
            format,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Always,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: if is_depth { &[] } else { std::slice::from_ref(Box::leak(Box::new(Some(format.into())))) },
        }),
        multiview: None,
        cache: None,
    })
}

impl GpuRenderer {
    /// The size here of a surface that programs think has this one.
    pub(super) fn real_size(&mut self, size: [u32; 2]) -> [u32; 2] {
        let real = grown(size, RESOLUTION.load(Ordering::Relaxed), self.device.limits().max_texture_dimension_2d);
        self.resizer.is_used |= real != size;
        real
    }

    /// The same picture with another size. The stencil of a depth buffer is lost.
    pub(super) fn resized(&mut self, from: &wgpu::Texture, [width, height]: [u32; 2]) -> wgpu::Texture {
        let whole = from.format();
        let plain = whole.remove_srgb_suffix();
        let other = plain.add_srgb_suffix();
        let looks = [plain, other];
        let to = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: whole,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: if other == plain { &[] } else { &looks },
        });
        let is_depth = whole.has_depth_aspect();
        let look = |texture: &wgpu::Texture, aspect| {
            // The host only knows the other formats of a texture that was made for them, which all of these are.
            texture.create_view(&wgpu::TextureViewDescriptor { aspect, ..Default::default() })
        };
        let all = wgpu::TextureAspect::All;
        let source = look(from, if is_depth { wgpu::TextureAspect::DepthOnly } else { all });
        let target = look(&to, all);
        let ratio = [from.width() as f32 / width as f32, from.height() as f32 / height as f32];
        let numbers = [ratio[0], ratio[1], 1.0 / width as f32, 1.0 / height as f32];
        let contents: Vec<u8> = numbers.iter().flat_map(|v| v.to_le_bytes()).collect();
        let (device, usage) = (&self.device, wgpu::BufferUsages::UNIFORM);
        let size = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("resize"), contents: &contents, usage });
        let pipeline = self.resizer.pipelines.entry(whole).or_insert_with(|| resizing(device, whole)).clone();
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: size.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&source) },
        ];
        if is_smooth(device, whole) && !is_depth {
            let sampler = self.resizer.sampler.get_or_insert_with(|| {
                let linear = wgpu::FilterMode::Linear;
                device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: linear, min_filter: linear, ..Default::default() })
            });
            entries.push(wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) });
        }
        let layout = &pipeline.get_bind_group_layout(0);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("resize"), layout, entries: &entries });
        let has_stencil = whole.has_stencil_aspect();
        self.record(|_, encoder| {
            let color = [Some(wgpu::RenderPassColorAttachment { view: &target, resolve_target: None, ops: Default::default() })];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("resize"),
                color_attachments: if is_depth { &[] } else { &color },
                depth_stencil_attachment: is_depth.then_some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: has_stencil
                        .then_some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
                }),
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        });
        to
    }

    /// Gives what is about to be drawn on the size that it should have now. Nothing may wait for it any more.
    pub(super) fn fit(&mut self, targets: &[Option<Target>], depth: Option<(u64, [u32; 2])>) {
        for target in targets.iter().flatten() {
            let size = self.real_size([target.width, target.height]);
            let texture = self.targets.get(&target.at).map(|s| s.texture.clone());
            if let Some(texture) = texture.filter(|t| [t.width(), t.height()] != size) {
                let new = self.resized(&texture, size);
                self.replace(target.at, new);
            }
        }
        let Some(key) = depth else { return };
        let size = self.real_size(key.1);
        let texture = self.depths.get(&key).map(|s| s.texture.clone());
        if let Some(texture) = texture.filter(|t| [t.width(), t.height()] != size) {
            let new = self.resized(&texture, size);
            if let Some(surface) = self.depths.get_mut(&key) {
                (surface.view, surface.texture) = (new.create_view(&Default::default()), new);
            }
        }
    }

    /// Whether `fit` would change anything.
    pub(super) fn fits(&mut self, targets: &[Option<Target>], depth: Option<(u64, [u32; 2])>) -> bool {
        let size = |t: &wgpu::Texture| [t.width(), t.height()];
        targets.iter().flatten().all(|t| {
            let wanted = self.real_size([t.width, t.height]);
            self.targets.get(&t.at).is_none_or(|s| size(&s.texture) == wanted)
        }) && depth.is_none_or(|key| {
            let wanted = self.real_size(key.1);
            self.depths.get(&key).is_none_or(|s| size(&s.texture) == wanted)
        })
    }

    /// The texture of a surface with the size that programs think it has.
    pub(super) fn native(&mut self, at: u64) -> Option<wgpu::Texture> {
        let (texture, size) = match (self.targets.get(&at), self.depth_at(at)) {
            (Some(s), _) => (s.texture.clone(), [s.target.width, s.target.height]),
            (_, Some(key)) => (self.depths[&key].texture.clone(), key.1),
            _ => return None,
        };
        let is_same = [texture.width(), texture.height()] == size;
        Some(if is_same { texture } else { self.resized(&texture, size) })
    }

    /// How many times larger a surface is here.
    pub(super) fn ratio(&self, at: u64) -> f32 {
        let of = |texture: &wgpu::Texture, width: u32| texture.width() as f32 / width.max(1) as f32;
        // Nothing has another size then.
        if !self.resizer.is_used {
            return 1.0;
        }
        match (self.targets.get(&at), self.depth_at(at)) {
            (Some(s), _) => of(&s.texture, s.target.width),
            (_, Some(key)) => of(&self.depths[&key].texture, key.1[0]),
            _ => 1.0,
        }
    }

    /// Tells a program how much larger its textures and its target are here than it thinks.
    pub(super) fn tell_sizes(&self, program: &Program, setup: &mut [u8], textures: &[(TextureKey, Sampler)], target: f32) {
        /// Where the size of the target is, and what is known about the first texture.
        const TARGET: usize = 12;
        const TEXTURES: usize = 48;
        if !self.resizer.is_used {
            return;
        }
        let read = |setup: &[u8], at: usize| setup.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        let ratio = |key: &TextureKey| {
            let is_surface = key.layers == 1 && key.levels == 1 && !key.is_volume;
            if is_surface { self.ratio(key.at) } else { 1.0 }
        };
        if program.wgsl.starts_with("struct Setup ") {
            if let Some(place) = setup.get_mut(TARGET..TARGET + 4) {
                place.copy_from_slice(&target.to_le_bytes());
            }
            for (i, (key, _)) in textures.iter().enumerate() {
                let (at, ratio) = (TEXTURES + i * 16, ratio(key));
                let Some(word) = read(setup, at).filter(|_| ratio != 1.0) else { continue };
                let word = word & !0xfff0 | ((ratio * 256.0).round() as u32).min(0xfff) << 4;
                setup[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
        } else if program.wgsl.trim_start().starts_with("struct Copy ") && setup.len() >= 24 {
            // The first place in the source, how far it is to the next pixel, and the corner in the target.
            let source = textures.first().map_or(1.0, |t| ratio(&t.0));
            let mut numbers: [f32; 6] = std::array::from_fn(|i| f32::from_bits(read(setup, i * 4).unwrap_or(0)));
            for side in 0..2 {
                let step = numbers[2 + side];
                let new = step * source / target;
                numbers[side] = numbers[side] * source + (new - step * source) * 0.5;
                numbers[2 + side] = new;
                numbers[4 + side] *= target;
            }
            numbers.iter().zip(setup.chunks_exact_mut(4)).for_each(|(v, b)| b.copy_from_slice(&v.to_le_bytes()));
        }
    }
}

/// Part of a target in real pixels.
pub(super) fn real_area([x, y, w, h]: Area, ratio: f32, real: [u32; 2]) -> Area {
    if ratio == 1.0 {
        return [x, y, w, h];
    }
    let side = |v: u32, most: u32| ((v as f32 * ratio).round() as u32).min(most);
    let (left, top) = (side(x, real[0]), side(y, real[1]));
    [left, top, side(x + w, real[0]) - left, side(y + h, real[1]) - top]
}

#[test]
fn only_screens_grow() {
    assert_eq!(grown([1920, 1080], 200, 16384), [3840, 2160]);
    assert_eq!(grown([1920, 1080], 100, 16384), [1920, 1080]);
    assert_eq!(grown([1920, 1080], 50, 16384), [960, 540]);
    assert_eq!(grown([1920, 1080], 800, 8192)[0], 1920 * 426 / 100, "no more than the host can do");
    assert_eq!(grown([1024, 1024], 200, 16384), [1024, 1024]);
    assert_eq!(grown([32, 32], 200, 16384), [32, 32]);
    assert_eq!(real_area([10, 0, 1910, 1080], 1.5, [2880, 1620]), [15, 0, 2865, 1620]);
}
