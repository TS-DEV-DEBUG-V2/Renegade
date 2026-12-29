// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/ahead.rs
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

//! A renderer on a thread of its own, so that the guest goes on while its last picture is still being drawn.

use std::collections::HashMap;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, OnceLock};

use renegademaxwell::render::{Clear, Draw, Image, Renderer, Target, TextureKey};

use crate::render::is_screen;
use crate::GpuRenderer;

/// How much work can wait. The guest stops when it is more, and also when it is a whole picture ahead.
const MOST_WAITING: usize = 2048;

enum Job {
    Clear(Clear),
    Draw(Draw),
    Upload(TextureKey, Vec<u8>),
    Written(u64, u64),
    Image(u64, Promise),
    Picture(u64, SyncSender<Option<(Vec<u8>, (u32, u32))>>),
}

/// A picture that will be there soon.
#[derive(Default)]
struct Late(OnceLock<Option<Image>>);

/// Whoever drops this without a picture has none, and nobody waits for ever.
struct Promise(Arc<Late>);

impl Drop for Promise {
    fn drop(&mut self) {
        let _ = self.0 .0.set(None);
    }
}

/// The texture of an image, once it is there.
pub fn texture_of(image: &Image) -> Option<wgpu::Texture> {
    if let Some(late) = image.downcast_ref::<Late>() {
        return texture_of(late.0.wait().as_ref()?);
    }
    image.downcast_ref::<wgpu::Texture>().cloned()
}

/// Hands everything to a `GpuRenderer` elsewhere, and only knows itself what the guest has to be told at once.
pub struct AheadRenderer {
    jobs: SyncSender<Job>,
    targets: HashMap<u64, Target>,
    /// The picture before, which has to be ready before another one starts.
    last: Option<Arc<Late>>,
}

impl AheadRenderer {
    /// `None` if there cannot be another thread.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Option<AheadRenderer> {
        let (jobs, waiting) = sync_channel(MOST_WAITING);
        let work = move || run(GpuRenderer::new(device, queue), waiting);
        std::thread::Builder::new().name("renderer".into()).spawn(work).ok()?;
        Some(AheadRenderer { jobs, targets: HashMap::new(), last: None })
    }

    fn send(&self, job: Job) {
        // This only fails if the thread is gone, and then there is nothing to draw with.
        let _ = self.jobs.send(job);
    }

    fn screen(&self, at: u64) -> Option<Target> {
        self.targets.get(&at).copied().filter(|t| is_screen(t.format))
    }
}

/// Ends when the guest drops its side.
fn run(mut renderer: GpuRenderer, jobs: Receiver<Job>) {
    for job in jobs {
        match job {
            Job::Clear(clear) => renderer.clear(clear),
            Job::Draw(draw) => renderer.draw(draw),
            Job::Upload(key, data) => renderer.upload(key, &data),
            Job::Written(at, size) => renderer.written(at, size),
            Job::Image(at, promise) => {
                let _ = promise.0 .0.set(renderer.image(at).map(|(image, _)| image));
            }
            Job::Picture(at, answer) => {
                let mut pixels = Vec::new();
                let size = renderer.picture(at, &mut pixels);
                let _ = answer.send(size.map(|size| (pixels, size)));
            }
        }
    }
}

impl Renderer for AheadRenderer {
    fn clear(&mut self, clear: Clear) {
        self.targets.extend(clear.target.map(|t| (t.at, t)));
        self.send(Job::Clear(clear));
    }

    fn draw(&mut self, draw: Draw) {
        // The renderer refuses these, and makes no targets for them.
        let is_circle = draw.textures.iter().any(|(key, _)| draw.targets.iter().flatten().any(|t| t.at == key.at));
        if !is_circle {
            self.targets.extend(draw.targets.iter().flatten().map(|t| (t.at, *t)));
        }
        self.send(Job::Draw(draw));
    }

    fn upload(&mut self, texture: TextureKey, data: &[u8]) {
        self.send(Job::Upload(texture, data.to_vec()));
    }

    fn has_target(&self, at: u64) -> bool {
        self.targets.contains_key(&at)
    }

    fn written(&mut self, at: u64, size: u64) {
        let before = self.targets.len();
        self.targets.retain(|t, _| !(at..at + size).contains(t));
        if self.targets.len() != before {
            self.send(Job::Written(at, size));
        }
    }

    fn image(&mut self, at: u64) -> Option<(Image, [u32; 2])> {
        let target = self.screen(at)?;
        let late = Arc::new(Late::default());
        self.send(Job::Image(at, Promise(late.clone())));
        // No more than a picture ahead, or what is seen would lag behind what is pressed.
        if let Some(last) = self.last.replace(late.clone()) {
            last.0.wait();
        }
        Some((late, [target.width, target.height]))
    }

    fn picture(&mut self, at: u64, pixels: &mut Vec<u8>) -> Option<(u32, u32)> {
        self.screen(at)?;
        let (answer, answered) = sync_channel(1);
        self.send(Job::Picture(at, answer));
        let (new, size) = answered.recv().ok()??;
        *pixels = new;
        Some(size)
    }
}
