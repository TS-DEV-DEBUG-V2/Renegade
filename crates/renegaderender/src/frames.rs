// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/frames.rs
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

//! Makes pictures between those of the program, so that motion looks smoother than the program is.
//! A picture is only shown once the next one is there, so what is seen comes up to one picture later.

use std::time::{Duration, Instant};

use wgpu::util::DeviceExt;

use crate::motion::{Motion, Ways};
use crate::lossless::{self, Lossless};
use crate::rife::{Rife, Seen};

/// How pictures are made.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Method {
    #[default]
    Off,
    /// Mixes both pictures, which needs almost nothing.
    Mix,
    /// Follows what moves.
    Motion,
    /// The same, with four times as many places to look at.
    Fine,
    /// A neural network that was trained for it.
    Rife,
    /// The shaders of the user's own `Lossless.dll`.
    Lossless,
}

/// The most pictures for one of the program.
pub const MOST_TIMES: u32 = 8;

/// When pictures come, and so when those between them have to be shown.
#[derive(Default)]
struct Pace {
    arrived: Option<Instant>,
    /// Seconds between two pictures. `None` before there are two that belong together.
    interval: Option<f32>,
}

impl Pace {
    /// Longer than this, and it is not motion any more.
    const LONGEST: f32 = 0.3;

    fn arrive(&mut self, now: Instant) {
        let gap = self.arrived.map(|a| now.duration_since(a).as_secs_f32()).filter(|&g| g < Self::LONGEST);
        self.interval = gap.map(|gap| self.interval.map_or(gap, |old| old + (gap - old) * 0.2));
        self.arrived = Some(now);
    }

    /// The step to show, of `times` until the new picture, and when the next one is due.
    fn step(&self, now: Instant, times: u32) -> (u32, Option<Instant>) {
        let (Some(arrived), Some(interval)) = (self.arrived, self.interval) else { return (times, None) };
        let each = (interval / times as f32).max(0.001);
        let step = (now.duration_since(arrived).as_secs_f32() / each) as u32 + 1;
        if step >= times {
            return (times, None);
        }
        (step, Some(arrived + Duration::from_secs_f32(each * step as f32)))
    }
}

/// How many pictures were shown in the last second.
struct Rate {
    since: Instant,
    count: u32,
    rate: f32,
}

struct Pipelines {
    take: wgpu::RenderPipeline,
    between: wgpu::RenderPipeline,
}

/// Everything that has the size of the picture.
struct Textures {
    size: [u32; 2],
    /// The picture before and the new one, in turns.
    pictures: [wgpu::TextureView; 2],
    /// How things move from one to the other.
    ways: Option<Ways>,
    /// What the network needs.
    seen: Option<Seen>,
    levels: Option<lossless::Levels>,
    result: wgpu::Texture,
}

pub struct Frames {
    method: Method,
    times: u32,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: Pipelines,
    motion: Motion,
    /// Made when it is first needed, as it is large.
    rife: Option<Rife>,
    lossless: Option<Lossless>,
    empty: wgpu::TextureView,
    textures: Option<Textures>,
    /// Which picture is the new one, and how many there are.
    new: usize,
    count: u32,
    pace: Pace,
    /// The step that the result shows.
    made: Option<u32>,
    rate: Rate,
}

const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy, Default)]
struct Numbers {
    part: [f32; 4],
    time: f32,
}

impl Numbers {
    fn bytes(&self) -> Vec<u8> {
        let [x, y, w, h] = self.part;
        [x, y, w, h, self.time, 0.0, 0.0, 0.0].into_iter().flat_map(f32::to_le_bytes).collect()
    }
}

/// The sizes to compare, each half of the one before. The first has no more than this many rows.
fn sizes([width, height]: [u32; 2]) -> Vec<[u32; 2]> {
    const MOST_ROWS: u32 = 540;
    const FEWEST_ROWS: u32 = 24;
    let mut size = [width, height];
    let mut all = Vec::new();
    while size[1] > MOST_ROWS / 2 {
        size = size.map(|v| (v / 2).max(1));
        if size[1] <= MOST_ROWS {
            break;
        }
    }
    loop {
        all.push(size);
        size = size.map(|v| (v / 2).max(1));
        if size[1] < FEWEST_ROWS {
            return all;
        }
    }
}

fn texture(device: &wgpu::Device, format: wgpu::TextureFormat, [width, height]: [u32; 2], levels: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("frames"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

impl Textures {
    fn new(device: &wgpu::Device, size: [u32; 2], method: Method) -> Textures {
        let mut sizes = sizes(size);
        if method == Method::Motion && sizes.len() > 1 {
            sizes.remove(0);
        }
        Textures {
            size,
            pictures: [(); 2].map(|_| texture(device, PICTURE, size, 1).create_view(&Default::default())),
            ways: matches!(method, Method::Motion | Method::Fine).then(|| Ways::new(device, sizes)),
            seen: None,
            levels: None,
            result: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("made"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: PICTURE,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            }),
        }
    }
}

impl Frames {
    pub fn new(device: &wgpu::Device) -> Frames {
        let module = device.create_shader_module(wgpu::include_wgsl!("frames.wgsl"));
        let stage = wgpu::ShaderStages::FRAGMENT;
        let mut entries = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: stage,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: stage,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ];
        entries.extend((2..4).map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: stage,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("frames"), entries: &entries });
        let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("frames"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&all),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview: None,
                cache: None,
            })
        };
        let linear = wgpu::FilterMode::Linear;
        Frames {
            method: Method::Off,
            times: 2,
            pipelines: Pipelines {
                take: pipeline("take", PICTURE),
                between: pipeline("between", PICTURE),
            },
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: linear,
                min_filter: linear,
                mipmap_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            }),
            motion: Motion::new(device),
            rife: None,
            lossless: None,
            empty: texture(device, PICTURE, [1, 1], 1).create_view(&Default::default()),
            layout,
            textures: None,
            new: 0,
            count: 0,
            pace: Pace::default(),
            made: None,
            rate: Rate { since: Instant::now(), count: 0, rate: 0.0 },
        }
    }

    /// Chooses how pictures are made, and how many are shown for each one of the program.
    pub fn set(&mut self, method: Method, times: u32) {
        let times = times.clamp(2, MOST_TIMES);
        if (self.method, self.times) != (method, times) {
            renegadelog::info!(Gpu, "Frame generation: {method:?}, {times} times");
            if method != self.method {
                self.forget();
            }
            (self.method, self.times, self.made) = (method, times, None);
        }
    }

    /// What [`Method::Lossless`] works with.
    pub fn set_lossless(&mut self, lossless: Lossless) {
        self.lossless = Some(lossless);
        self.forget();
    }

    pub fn has_lossless(&self) -> bool {
        self.lossless.is_some()
    }

    pub fn is_on(&self) -> bool {
        self.method != Method::Off
    }

    /// How many pictures are shown in a second.
    pub fn rate(&self) -> f32 {
        self.rate.rate
    }

    /// The next picture has nothing to do with what came before.
    pub fn forget(&mut self) {
        (self.textures, self.count, self.pace, self.made) = (None, 0, Pace::default(), None);
    }

    fn pass(
        &self,
        (device, encoder): (&wgpu::Device, &mut wgpu::CommandEncoder),
        pipeline: &wgpu::RenderPipeline,
        numbers: Numbers,
        from: [&wgpu::TextureView; 2],
        to: &wgpu::TextureView,
    ) {
        let usage = wgpu::BufferUsages::UNIFORM;
        let contents = &numbers.bytes();
        let numbers = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("frames"), contents, usage });
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: numbers.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
        ];
        entries.extend(from.iter().zip(2..).map(|(view, binding)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        }));
        let group =
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("frames"), layout: &self.layout, entries: &entries });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frames"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, resolve_target: None, ops: Default::default() })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Takes a new picture of the program: part of a texture, given as left, top, width and height, and maybe mirrored.
    pub fn take(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        from: &wgpu::Texture,
        area: [u32; 4],
        mirrored: [bool; 2],
        now: Instant,
    ) {
        let size = [area[2].max(1), area[3].max(1)];
        if self.textures.as_ref().is_none_or(|t| t.size != size) {
            let mut textures = Textures::new(device, size, self.method);
            if self.method == Method::Rife {
                textures.seen = Some(self.rife.get_or_insert_with(|| Rife::new(device)).prepare(device, size));
            }
            if let (Method::Lossless, Some(lossless)) = (self.method, &self.lossless) {
                textures.levels = Some(lossless.prepare(device, size));
            }
            (self.textures, self.count) = (Some(textures), 0);
        }
        self.new = 1 - self.new;
        self.count = (self.count + 1).min(2);
        self.made = None;
        self.pace.arrive(now);
        let Some(mut textures) = self.textures.take() else { return };
        let side = |i: usize, whole: u32| {
            let (start, size, whole) = (area[i] as f32, area[i + 2] as f32, whole as f32);
            if mirrored[i] { ((start + size) / whole, -size / whole) } else { (start / whole, size / whole) }
        };
        let (x, y) = (side(0, from.width()), side(1, from.height()));
        let numbers = Numbers { part: [x.0, y.0, x.1, y.1], ..Default::default() };
        let source = from.create_view(&Default::default());
        let picture = &textures.pictures[self.new];
        self.pass((device, encoder), &self.pipelines.take, numbers, [&source, &self.empty], picture);
        if let Some(ways) = &textures.ways {
            self.motion.take(device, encoder, ways, picture, self.new);
            if self.count == 2 {
                self.motion.follow(device, encoder, ways, self.new);
            }
        }
        if let (Some(rife), Some(seen)) = (&self.rife, &textures.seen) {
            rife.take(device, encoder, seen, picture, self.new);
        }
        if let (Some(lossless), Some(levels)) = (&self.lossless, &mut textures.levels) {
            lossless.take(device, encoder, levels, picture);
        }
        self.textures = Some(textures);
    }

    /// The picture for this moment, and when the next one is due. `None` if there is nothing to make pictures from.
    pub fn show(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        now: Instant,
    ) -> Option<(wgpu::Texture, Option<Instant>)> {
        if self.count < 2 || !self.is_on() {
            return None;
        }
        let (step, next) = self.pace.step(now, self.times);
        let textures = self.textures.take()?;
        if self.made != Some(step) {
            self.made = Some(step);
            let time = step as f32 / self.times as f32;
            let [before, after] = [1 - self.new, self.new].map(|i| &textures.pictures[i]);
            let to = textures.result.create_view(&Default::default());
            if step == self.times {
                let numbers = Numbers { part: [0.0, 0.0, 1.0, 1.0], time };
                self.pass((device, encoder), &self.pipelines.take, numbers, [after, before], &to);
            } else if let Some(ways) = &textures.ways {
                self.motion.show(device, encoder, ways, [before, after], time, &to);
            } else if let (Some(rife), Some(seen)) = (&self.rife, &textures.seen) {
                rife.show(device, encoder, seen, ([before, after], self.new), time, &to);
            } else if let (Some(lossless), Some(levels)) = (&self.lossless, &textures.levels) {
                lossless.show(device, encoder, levels, [before, after], time, &to);
            } else {
                let numbers = Numbers { time, ..Default::default() };
                self.pass((device, encoder), &self.pipelines.between, numbers, [before, after], &to);
            }
            self.rate.count += 1;
        }
        let passed = now.duration_since(self.rate.since).as_secs_f32();
        if passed >= 1.0 {
            self.rate = Rate { since: now, count: 0, rate: self.rate.count as f32 / passed };
        }
        let result = textures.result.clone();
        self.textures = Some(textures);
        Some((result, next))
    }
}

#[test]
fn pictures_are_spread_over_time() {
    let start = Instant::now();
    let after = |ms: u64| start + Duration::from_millis(ms);
    let mut pace = Pace::default();
    pace.arrive(start);
    assert_eq!(pace.step(after(0), 4), (4, None), "one picture alone is shown as it is");
    pace.arrive(after(40));
    assert_eq!(pace.step(after(40), 4).0, 1);
    assert_eq!(pace.step(after(51), 4).0, 2);
    let (step, next) = pace.step(after(65), 4);
    let next = next.unwrap().duration_since(start).as_millis();
    assert!(step == 3 && (69..=70).contains(&next), "{step} {next}");
    assert_eq!(pace.step(after(75), 4), (4, None));
    pace.arrive(after(2000));
    assert_eq!(pace.step(after(2000), 4), (4, None), "after a pause nothing moves");
}

#[test]
fn sizes_get_smaller() {
    assert_eq!(sizes([1920, 1080]), [[960, 540], [480, 270], [240, 135], [120, 67], [60, 33]]);
    assert_eq!(sizes([1280, 720])[0], [640, 360]);
    assert_eq!(sizes([320, 240])[0], [320, 240]);
    assert_eq!(sizes([64, 16]).len(), 1);
}
