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
    brightness: wgpu::RenderPipeline,
    half: wgpu::RenderPipeline,
    search: wgpu::RenderPipeline,
    calm: wgpu::RenderPipeline,
    compare: wgpu::RenderPipeline,
    between: wgpu::RenderPipeline,
}

/// Everything that has the size of the picture.
struct Textures {
    size: [u32; 2],
    /// The picture before and the new one, in turns.
    pictures: [wgpu::TextureView; 2],
    /// How bright they are, in several sizes.
    lights: [wgpu::Texture; 2],
    /// What was found in each of these sizes.
    ways: Vec<wgpu::TextureView>,
    /// The last of them without mistakes.
    calm: Vec<wgpu::TextureView>,
    cut: wgpu::TextureView,
    result: wgpu::Texture,
}

pub struct Frames {
    method: Method,
    times: u32,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: Pipelines,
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

const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
const WAY: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
const PICTURE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy, Default)]
struct Numbers {
    part: [f32; 4],
    texel: [f32; 2],
    level: f32,
    time: f32,
    reach: i32,
    follows: u32,
}

impl Numbers {
    fn bytes(&self) -> Vec<u8> {
        let ([x, y, w, h], [across, down]) = (self.part, self.texel);
        let floats = [x, y, w, h, across, down, self.level, self.time].into_iter().map(f32::to_bits);
        floats.chain([self.reach as u32, self.follows, 0, 0]).flat_map(|v| v.to_le_bytes()).collect()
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
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Textures {
        let sizes = sizes(size);
        let view = |format, size| texture(device, format, size, 1).create_view(&Default::default());
        Textures {
            size,
            pictures: [(); 2].map(|_| view(PICTURE, size)),
            lights: [(); 2].map(|_| texture(device, LIGHT, sizes[0], sizes.len() as u32)),
            ways: sizes.iter().map(|&s| view(WAY, s)).collect(),
            calm: sizes.iter().take(2).map(|&s| view(WAY, s)).collect(),
            cut: view(LIGHT, [1, 1]),
            result: texture(device, PICTURE, size, 1),
        }
    }
}

/// One size of a texture.
fn level(texture: &wgpu::Texture, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { base_mip_level: level, mip_level_count: Some(1), ..Default::default() })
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
        entries.extend((2..6).map(|binding| wgpu::BindGroupLayoutEntry {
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
                brightness: pipeline("brightness", LIGHT),
                half: pipeline("half", LIGHT),
                search: pipeline("search", WAY),
                calm: pipeline("calm", WAY),
                compare: pipeline("compare", LIGHT),
                between: pipeline("between", PICTURE),
            },
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: linear,
                min_filter: linear,
                mipmap_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            }),
            empty: texture(device, WAY, [1, 1], 1).create_view(&Default::default()),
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
            if method == Method::Off || self.method == Method::Off {
                self.forget();
            }
            (self.method, self.times, self.made) = (method, times, None);
        }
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
        from: [&wgpu::TextureView; 4],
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
            (self.textures, self.count) = (Some(Textures::new(device, size)), 0);
        }
        self.new = 1 - self.new;
        self.count = (self.count + 1).min(2);
        self.made = None;
        self.pace.arrive(now);
        let Some(textures) = self.textures.take() else { return };
        let empty = &self.empty;
        let side = |i: usize, whole: u32| {
            let (start, size, whole) = (area[i] as f32, area[i + 2] as f32, whole as f32);
            if mirrored[i] { ((start + size) / whole, -size / whole) } else { (start / whole, size / whole) }
        };
        let (x, y) = (side(0, from.width()), side(1, from.height()));
        let numbers = Numbers { part: [x.0, y.0, x.1, y.1], ..Default::default() };
        let source = from.create_view(&Default::default());
        let picture = &textures.pictures[self.new];
        self.pass((device, encoder), &self.pipelines.take, numbers, [&source, empty, empty, empty], picture);
        if matches!(self.method, Method::Motion | Method::Fine) {
            let light = &textures.lights[self.new];
            let nothing = Numbers::default();
            self.pass((device, encoder), &self.pipelines.brightness, nothing, [picture, empty, empty, empty], &level(light, 0));
            for i in 1..light.mip_level_count() {
                let larger = level(light, i - 1);
                self.pass((device, encoder), &self.pipelines.half, nothing, [&larger, empty, empty, empty], &level(light, i));
            }
            if self.count == 2 {
                self.follow(device, encoder, &textures);
            }
        }
        self.textures = Some(textures);
    }

    /// The size in which the search ends.
    fn finest(&self, textures: &Textures) -> usize {
        let is_fine = self.method == Method::Fine || textures.ways.len() < 2;
        !is_fine as usize
    }

    /// Finds out how things moved.
    fn follow(&self, device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder, textures: &Textures) {
        const REACH: i32 = 4;
        let empty = &self.empty;
        let [before, after] = [1 - self.new, self.new].map(|i| textures.lights[i].create_view(&Default::default()));
        let light = &textures.lights[0];
        let numbers = |i: usize| {
            let size = light.size().mip_level_size(i as u32, wgpu::TextureDimension::D2);
            Numbers { texel: [1.0 / size.width as f32, 1.0 / size.height as f32], level: i as f32, ..Default::default() }
        };
        let (last, finest) = (textures.ways.len() - 1, self.finest(textures));
        for i in (finest..=last).rev() {
            let (coarser, reach) = if i == last { (empty, REACH) } else { (&textures.ways[i + 1], 0) };
            let numbers = Numbers { reach, ..numbers(i) };
            self.pass((device, encoder), &self.pipelines.search, numbers, [&before, &after, coarser, empty], &textures.ways[i]);
        }
        let (ways, calm) = (&textures.ways[finest], &textures.calm[finest]);
        self.pass((device, encoder), &self.pipelines.calm, numbers(finest), [empty, empty, ways, empty], calm);
        let numbers = numbers(last.min(2));
        self.pass((device, encoder), &self.pipelines.compare, numbers, [&before, &after, calm, empty], &textures.cut);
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
            let follows = (self.method != Method::Mix) as u32;
            let numbers = Numbers { time: step as f32 / self.times as f32, follows, ..Default::default() };
            let [before, after] = [1 - self.new, self.new].map(|i| &textures.pictures[i]);
            let to = textures.result.create_view(&Default::default());
            if step == self.times {
                let numbers = Numbers { part: [0.0, 0.0, 1.0, 1.0], ..numbers };
                self.pass((device, encoder), &self.pipelines.take, numbers, [after, before, &self.empty, &self.empty], &to);
            } else {
                let calm = if follows == 1 { &textures.calm[self.finest(&textures)] } else { &self.empty };
                self.pass((device, encoder), &self.pipelines.between, numbers, [before, after, calm, &textures.cut], &to);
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
