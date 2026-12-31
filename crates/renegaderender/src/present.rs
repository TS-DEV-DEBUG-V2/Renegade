// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/present.rs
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

//! Shows a finished picture, as large as fits without changing its shape.

use wgpu::util::DeviceExt;

use crate::colors::Colors;
use crate::filter::{Filter, Filters};
use crate::fsr::Sharpener;

pub struct Presenter {
    filters: Filters,
    filter: Filter,
    /// How much is sharpened after AMD's way, in percent.
    sharpness: u32,
    sharpener: Sharpener,
    /// Whether the picture covers the whole window, whatever its shape is.
    fills: bool,
    colors: (Colors, wgpu::Buffer),
    sampler: wgpu::Sampler,
    /// The texture for pictures that come as pixels.
    own: Option<wgpu::Texture>,
    picture: Option<Picture>,
}

struct Picture {
    texture: wgpu::Texture,
    area: [u32; 4],
    mirrored: [bool; 2],
    bind_group: wgpu::BindGroup,
}

impl Presenter {
    /// `format` is the format of the views to draw on. It should not be an sRGB one, as pictures already are sRGB.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Presenter {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let filters = Filters::new(device, format);
        let sharpener = Sharpener::new(device, format, filters.sharpen.clone(), &filters.layout, &sampler);
        let filter = Filter::default();
        let colors = (Colors::default(), Colors::default().buffer(device));
        Presenter { colors, filters, filter, sharpness: 0, sharpener, fills: false, sampler, own: None, picture: None }
    }

    /// How it is made larger from now on.
    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
    }

    /// How much `Filter::Fsr` sharpens, in percent.
    pub fn set_sharpness(&mut self, percent: u32) {
        self.sharpness = percent;
    }

    /// How bright and colorful pictures are from now on.
    pub fn set_colors(&mut self, queue: &wgpu::Queue, colors: Colors) {
        if self.colors.0 != colors {
            self.colors.0 = colors;
            colors.write(queue, &self.colors.1);
        }
    }

    /// Whether the picture may lose its shape to cover everything.
    pub fn set_fills(&mut self, fills: bool) {
        self.fills = fills;
    }

    /// Replaces the picture. `rgba` holds 4 bytes per pixel, top row first.
    pub fn set_picture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, rgba: &[u8]) {
        assert_eq!(rgba.len(), width as usize * height as usize * 4);
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        if self.own.as_ref().is_none_or(|own| own.size() != size) {
            self.own = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some("picture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }));
            self.picture = None;
        }
        let texture = self.own.clone().expect("just made");
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: None };
        queue.write_texture(texture.as_image_copy(), rgba, layout, size);
        self.set_texture(device, &texture, [0, 0, width, height], [false; 2]);
    }

    /// Shows part of a texture, given as left, top, width and height, and maybe mirrored sideways or upside down.
    pub fn set_texture(&mut self, device: &wgpu::Device, texture: &wgpu::Texture, area: [u32; 4], mirrored: [bool; 2]) {
        if self.picture.as_ref().is_some_and(|p| p.texture == *texture && (p.area, p.mirrored) == (area, mirrored)) {
            return;
        }
        let (whole, [x, y, w, h]) = (texture.size(), area.map(|v| v as f32));
        let side = |start: f32, size: f32, whole: u32, mirrored: bool| {
            let whole = whole as f32;
            if mirrored { ((start + size) / whole, -size / whole) } else { (start / whole, size / whole) }
        };
        let (x, y) = (side(x, w, whole.width, mirrored[0]), side(y, h, whole.height, mirrored[1]));
        let part: Vec<u8> = [x.0, y.0, x.1, y.1].iter().flat_map(|v| v.to_le_bytes()).collect();
        let part = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("part"),
            contents: &part,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let view = texture.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picture"),
            layout: &self.filters.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: part.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: self.colors.1.as_entire_binding() },
            ],
        });
        self.picture = Some(Picture { texture: texture.clone(), area, mirrored, bind_group });
    }

    /// Where the picture is on a view of the given size: left, top, width and height.
    pub fn place(&self, (width, height): (u32, u32)) -> Option<[f32; 4]> {
        let [_, _, wide, high] = self.picture.as_ref()?.area.map(|v| v as f32);
        let (width, height) = (width as f32, height as f32);
        if self.fills {
            return (width > 0.0 && height > 0.0).then_some([0.0, 0.0, width, height]);
        }
        let scale = (width / wide).min(height / high);
        // Rounding could make it a little larger than the window, which is not allowed.
        let (w, h) = ((wide * scale).min(width), (high * scale).min(height));
        let side = |space: f32, size: f32| ((space - size) / 2.0).floor().max(0.0);
        let (x, y) = (side(width, w), side(height, h));
        let place = [x, y, w.min(width - x), h.min(height - y)];
        (place[2] > 0.0 && place[3] > 0.0).then_some(place)
    }

    /// The texture of the picture, which part of it shows, and whether it is mirrored.
    pub fn source(&self) -> Option<(&wgpu::Texture, [u32; 4], [bool; 2])> {
        self.picture.as_ref().map(|p| (&p.texture, p.area, p.mirrored))
    }

    /// Forgets the picture.
    pub fn clear(&mut self) {
        (self.own, self.picture) = (None, None);
    }

    /// Draws the picture on a view of the given size, with black around it.
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, (width, height): (u32, u32)) {
        if let (Filter::Fsr, 1.., Some(picture), Some(place)) = (self.filter, self.sharpness, &self.picture, self.place((width, height))) {
            let size = [place[2], place[3]].map(|side| (side as u32).max(1));
            let enlarge = |pass: &mut wgpu::RenderPass| {
                pass.set_pipeline(self.filters.pipeline(self.filter));
                pass.set_bind_group(0, &picture.bind_group, &[]);
                pass.draw(0..3, 0..1);
            };
            let place = [place[0], place[1], size[0] as f32, size[1] as f32];
            return self.sharpener.draw(encoder, size, self.sharpness, enlarge, |encoder, pipeline, group| {
                Presenter::show(encoder, view, Some((pipeline, group, place)));
            });
        }
        let place = self.place((width, height));
        let picture = self.picture.as_ref().zip(place).map(|(p, place)| (self.filters.pipeline(self.filter), &p.bind_group, place));
        Presenter::show(encoder, view, picture);
    }

    fn show(
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        picture: Option<(&wgpu::RenderPipeline, &wgpu::BindGroup, [f32; 4])>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        let Some((pipeline, group, [x, y, w, h])) = picture else { return };
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}
