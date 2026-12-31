// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/passes.rs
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

//! Commands that are recorded on other threads. The host's driver and wgpu take a while for each draw, and the order only
//! matters once everything is handed over.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use super::*;

/// A target of a pass, and the color that it gets first.
pub(super) type Attached = (wgpu::TextureView, Option<[f32; 4]>);

/// All that a pass needs, wherever it is recorded.
pub(super) struct Pass {
    pub builder: Arc<Builder>,
    pub colors: Vec<Option<Attached>>,
    /// With what the depth buffer and the stencil get first.
    pub depth: Option<(wgpu::TextureView, Option<f32>, Option<u8>)>,
    pub draws: Vec<Waiting>,
    pub groups: Vec<groups::Bound>,
    pub vertices: sending::Place,
    pub indices: sending::Place,
    /// How many instances some draws have, and the place of each draw in there.
    pub counted: Option<(wgpu::Buffer, Vec<u64>)>,
    /// Where draws are counted, and the number of the count for each.
    pub counts: Option<(wgpu::QuerySet, Vec<Option<u32>>)>,
    pub ratio: f32,
    pub real: [u32; 2],
}

/// Commands in the order in which the host gets them.
pub(super) enum Piece {
    Here(wgpu::CommandEncoder),
    /// Somebody else is at it.
    Elsewhere(Receiver<wgpu::CommandBuffer>),
}

impl Piece {
    pub fn get(self) -> Option<wgpu::CommandBuffer> {
        match self {
            Piece::Here(commands) => Some(commands.finish()),
            Piece::Elsewhere(commands) => commands.recv().ok(),
        }
    }
}

/// A pass, some jobs or copies. Everything they need was decided before.
pub(super) type Step = Box<dyn FnOnce(&mut wgpu::CommandEncoder) + Send>;

type Job = (wgpu::Device, Vec<Step>, Sender<wgpu::CommandBuffer>);

/// The threads. They end with this.
#[derive(Default)]
pub(super) struct Recorders {
    jobs: Option<Sender<Job>>,
}

impl Recorders {
    /// Hands over steps that belong together.
    pub fn take(&mut self, device: &wgpu::Device, steps: Vec<Step>) -> Piece {
        let jobs = self.jobs.get_or_insert_with(start);
        let (done, commands) = channel();
        let _ = jobs.send((device.clone(), steps, done));
        Piece::Elsewhere(commands)
    }
}

fn start() -> Sender<Job> {
    let (jobs, waiting) = channel::<Job>();
    let waiting = Arc::new(Mutex::new(waiting));
    // Half of the processor has other things to do, but one thread is always there.
    let count = std::thread::available_parallelism().map_or(1, |n| n.get() / 3).clamp(1, 4);
    for _ in 0..count {
        let waiting = waiting.clone();
        let work = move || loop {
            let job = waiting.lock().unwrap_or_else(|e| e.into_inner()).recv();
            let Ok((device, steps, done)) = job else { return };
            let mut encoder = device.create_command_encoder(&Default::default());
            steps.into_iter().for_each(|step| step(&mut encoder));
            let _ = done.send(encoder.finish());
        };
        // Without a thread the pass is lost with its sender, and the host only misses these draws.
        let _ = std::thread::Builder::new().name("passes".into()).spawn(work);
    }
    jobs
}

impl Pass {
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder) {
        let color = |[r, g, b, a]: [f32; 4]| wgpu::Color { r: r as f64, g: g as f64, b: b as f64, a: a as f64 };
        let attach = |(view, clear): &'_ Attached| (view.clone(), clear.map_or(wgpu::LoadOp::Load, |c| wgpu::LoadOp::Clear(color(c))));
        let colors: Vec<_> = self.colors.iter().map(|c| c.as_ref().map(attach)).collect();
        let attachments: Vec<_> = colors
            .iter()
            .map(|c| {
                c.as_ref().map(|(view, load)| wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: *load, store: wgpu::StoreOp::Store },
                })
            })
            .collect();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("guest"),
            color_attachments: &attachments,
            depth_stencil_attachment: self.depth.as_ref().map(|(view, depth, stencil)| wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: depth.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: Some(wgpu::Operations {
                    load: stencil.map_or(wgpu::LoadOp::Load, |v| wgpu::LoadOp::Clear(v as u32)),
                    store: wgpu::StoreOp::Store,
                }),
            }),
            occlusion_query_set: self.counts.as_ref().map(|c| &c.0),
            ..Default::default()
        });
        let mut counted = None;
        let mut last = None;
        for (i, (draw, group)) in self.draws.iter().zip(&self.groups).enumerate() {
            let number = self.counts.as_ref().and_then(|c| c.1[i]);
            if number != counted {
                if counted.is_some() {
                    pass.end_occlusion_query();
                }
                if let Some(number) = number {
                    pass.begin_occlusion_query(number);
                }
                counted = number;
            }
            // Only what is different from the draw before.
            let before = i.checked_sub(1).map(|i| (&self.draws[i], &self.groups[i]));
            let is_new = |same: fn(&Waiting, &Waiting) -> bool| !before.is_some_and(|(b, _)| same(b, draw));
            if is_new(|a, b| Arc::ptr_eq(&a.pipeline, &b.pipeline)) {
                let Some(Built::Draw(pipeline, _)) = self.builder.get(&draw.pipeline) else { continue };
                pass.set_pipeline(pipeline);
            }
            if !before.is_some_and(|(_, before)| before.group == group.group && before.offsets == group.offsets) {
                pass.set_bind_group(0, &group.group, &group.offsets);
            }
            if let Some(samplers) = group.samplers.as_ref().filter(|s| !before.is_some_and(|(_, b)| b.samplers.as_ref() == Some(s))) {
                pass.set_bind_group(1, samplers, &[]);
            }
            if is_new(|a, b| a.area == b.area) {
                let [x, y, w, h] = scaled::real_area(draw.area, self.ratio, self.real);
                pass.set_scissor_rect(x, y, w, h);
            }
            if is_new(|a, b| a.blend_constant == b.blend_constant) {
                pass.set_blend_constant(color(draw.blend_constant));
            }
            if is_new(|a, b| a.stencil_reference == b.stencil_reference) {
                pass.set_stencil_reference(draw.stencil_reference as u32);
            }
            match draw.vertices.as_ref().filter(|_| is_new(|a, b| a.vertices == b.vertices)) {
                Some(Mesh::Here(at)) => pass.set_vertex_buffer(0, self.vertices.from(*at)),
                Some(Mesh::Kept(buffer)) => pass.set_vertex_buffer(0, buffer.slice(..)),
                None => {}
            }
            if draw.has_rows {
                pass.set_vertex_buffer(draw.vertices.is_some() as u32, self.vertices.from(draw.rows));
            }
            // Indices of the batch are all in one buffer.
            let first = counted::first_index(&draw.indices);
            let source = if let Mesh::Here(_) = &draw.indices { Mesh::Here(0) } else { draw.indices.clone() };
            if last.as_ref() != Some(&source) {
                let data = if let Mesh::Kept(buffer) = &source { buffer.slice(..) } else { self.indices.from(0) };
                pass.set_index_buffer(data, wgpu::IndexFormat::Uint32);
                last = Some(source);
            }
            match self.counted.as_ref().filter(|_| draw.counted.is_some()) {
                Some((counts, places)) => pass.draw_indexed_indirect(counts, places[i]),
                None => pass.draw_indexed(first..first + draw.count, 0, 0..draw.instances),
            }
        }
        if counted.is_some() {
            pass.end_occlusion_query();
        }
    }
}
