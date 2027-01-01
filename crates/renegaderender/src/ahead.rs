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

mod moves;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use renegademaxwell::render::{Clear, Draw, Format, Image, Job as Compute, Kind, Part, Renderer, Target, TextureKey};

use crate::render::{is_like, is_part_like, is_screen, Announcer};
use crate::{Builder, GpuRenderer};

/// How much work is handed over at once. Waking the other thread takes longer than most draws do.
const TOGETHER: usize = 24;
/// How many times that can wait. The guest stops when it is more, and also when it is a whole picture ahead.
const MOST_WAITING: usize = 96;

/// How many pictures can wait while a program loads.
const MOST_PICTURES: usize = 3;
/// A program that takes longer than this for a picture is not being played.
const SLOW: Duration = Duration::from_millis(100);

impl Job {
    /// Whether nobody needs it before something else comes.
    fn can_wait(&self) -> bool {
        matches!(self, Job::Clear(_) | Job::Draw(_) | Job::Compute(_) | Job::EndCount(_) | Job::Compose(..) | Job::Written(..))
    }
}

enum Job {
    Clear(Clear),
    Draw(Draw),
    Compute(Compute),
    Storage(Vec<(u64, u32)>, SyncSender<Vec<Option<Vec<u8>>>>),
    StorageLater(Vec<(u64, u32)>, Sender<Vec<Option<Vec<u8>>>>),
    /// Somebody waits for the host.
    Hurry,
    EndCount(u64),
    /// Hands over which groups of draws were seen.
    Counts,
    Upload(TextureKey, Vec<u8>),
    Start(Target, Vec<u8>),
    Compose(TextureKey, Vec<Part>),
    Written(u64, u64),
    Image(u64, Promise),
    Contents(u64, SyncSender<Option<renegademaxwell::render::Contents>>),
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
    jobs: SyncSender<Vec<Job>>,
    /// What was not handed over yet.
    collected: Vec<Job>,
    device: wgpu::Device,
    targets: BTreeMap<u64, Target>,
    /// Addresses of depth buffers.
    depths: BTreeSet<u64>,
    /// Pictures that may not be ready. Usually only the one before.
    last: Vec<Arc<Late>>,
    /// Which groups of draws were seen, as far as that is known.
    seen: HashMap<u64, bool>,
    counts: Receiver<Vec<(u64, bool)>>,
    /// When the guest asked for the one before.
    asked: Instant,
    /// When it was asked which groups were seen.
    asked_counts: Instant,
    announcer: Announcer,
    moves: moves::Moves,
}

impl AheadRenderer {
    /// `None` if there cannot be another thread.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Option<AheadRenderer> {
        let builder = Builder::new(device.clone());
        AheadRenderer::with(device, queue, builder)
    }

    /// With what builds the pipelines, which can be the same for several renderers.
    pub fn with(device: wgpu::Device, queue: wgpu::Queue, builder: Arc<Builder>) -> Option<AheadRenderer> {
        let (jobs, waiting) = sync_channel(MOST_WAITING);
        let renderer = GpuRenderer::with(device.clone(), queue, builder.clone());
        let (tell, counts) = channel();
        let work = move || run(renderer, waiting, tell);
        std::thread::Builder::new().name("renderer".into()).spawn(work).ok()?;
        Some(AheadRenderer {
            jobs,
            collected: Vec::with_capacity(TOGETHER),
            device,
            targets: BTreeMap::new(),
            depths: BTreeSet::new(),
            last: Vec::new(),
            seen: HashMap::new(),
            counts,
            asked: Instant::now(),
            asked_counts: Instant::now(),
            announcer: Announcer::new(builder),
            moves: moves::Moves::default(),
        })
    }

    fn send(&mut self, job: Job) {
        let can_wait = job.can_wait();
        self.collected.push(job);
        if !can_wait || self.collected.len() >= TOGETHER {
            let jobs = std::mem::replace(&mut self.collected, Vec::with_capacity(TOGETHER));
            // This only fails if the thread is gone, and then there is nothing to draw with.
            let _ = self.jobs.send(jobs);
        }
    }

    fn screen(&self, at: u64) -> Option<Target> {
        self.targets.get(&at).copied().filter(|t| is_screen(t.format))
    }
}

/// Ends when the guest drops its side.
fn run(mut renderer: GpuRenderer, jobs: Receiver<Vec<Job>>, counts: Sender<Vec<(u64, bool)>>) {
    renegadelog::threads::set(renegadelog::threads::Role::Renderer);
    for job in jobs.into_iter().flatten() {
        match job {
            Job::Clear(clear) => renderer.clear(clear),
            Job::Draw(draw) => renderer.draw(draw),
            Job::Compute(job) => renderer.compute(job),
            Job::Storage(buffers, answer) => {
                let _ = answer.send(renderer.storage(&buffers));
            }
            Job::StorageLater(buffers, answer) => renderer.send_storage(&buffers, answer),
            Job::Hurry => renderer.wait(),
            Job::EndCount(group) => renderer.end_count(group),
            Job::Counts => {
                let new = renderer.collect_counts();
                if !new.is_empty() {
                    let _ = counts.send(new);
                }
            }
            Job::Upload(key, data) => renderer.upload(key, &data),
            Job::Start(target, pixels) => renderer.start(target, pixels),
            Job::Compose(key, parts) => renderer.compose(key, &parts),
            Job::Written(at, size) => renderer.written(at, size),
            Job::Image(at, promise) => {
                renderer.image_then(at, move |image| drop(promise.0 .0.set(image)));
            }
            Job::Contents(at, answer) => {
                let _ = answer.send(renderer.contents(at));
            }
            Job::Picture(at, answer) => {
                let mut pixels = Vec::new();
                let size = renderer.picture(at, &mut pixels);
                let _ = answer.send(size.map(|size| (pixels, size)));
            }
        }
    }
}

impl AheadRenderer {
    /// Remembers what is where now. Memory that had a picture in it can become a depth buffer, and the other way around.
    fn drawn(&mut self, targets: impl IntoIterator<Item = Target>, depth: Option<u64>) {
        for target in targets {
            if self.targets.get(&target.at) != Some(&target) {
                self.depths.remove(&target.at);
                self.targets.insert(target.at, target);
            }
            self.moves.touch(target.at);
        }
        if let Some(at) = depth {
            self.moves.touch(at);
            if !self.depths.contains(&at) {
                self.targets.remove(&at);
                self.depths.insert(at);
            }
        }
    }
}

impl Renderer for AheadRenderer {
    fn clear(&mut self, clear: Clear) {
        self.drawn(clear.target, clear.depth.map(|d| d.0).or(clear.stencil.map(|s| s.0)));
        self.announcer.clear(&clear);
        self.send(Job::Clear(clear));
    }

    fn draw(&mut self, draw: Draw) {
        self.drawn(draw.targets.iter().flatten().copied(), draw.depth.map(|d| d.at));
        self.announcer.draw(&draw);
        self.send(Job::Draw(draw));
    }

    fn compute(&mut self, job: Compute) {
        // Flat images become surfaces.
        for i in job.images.iter().filter(|i| i.layers == 1 && !i.is_volume) {
            self.depths.remove(&i.at);
            self.moves.touch(i.at);
            self.targets.insert(i.at, Target { at: i.at, width: i.width, height: i.height, format: i.format });
        }
        self.announcer.job(&job);
        self.send(Job::Compute(job));
    }

    fn storage(&mut self, buffers: &[(u64, u32)]) -> Vec<Option<Vec<u8>>> {
        let (answer, answered) = sync_channel(1);
        self.send(Job::Storage(buffers.to_vec(), answer));
        answered.recv().unwrap_or_default()
    }

    fn storage_later(&mut self, buffers: &[(u64, u32)]) -> Option<Receiver<Vec<Option<Vec<u8>>>>> {
        let (answer, answered) = channel();
        self.send(Job::StorageLater(buffers.to_vec(), answer));
        Some(answered)
    }

    fn hurry(&mut self) {
        self.send(Job::Hurry);
    }

    fn look(&mut self) -> bool {
        self.device.poll(wgpu::Maintain::Poll);
        true
    }

    fn can_count(&self) -> bool {
        true
    }

    fn end_count(&mut self, group: u64) {
        self.send(Job::EndCount(group));
    }

    fn is_seen(&mut self, group: u64) -> Option<bool> {
        self.counts.try_iter().for_each(|new| self.seen.extend(new));
        let known = self.seen.remove(&group);
        // Asking wakes the other thread, and results do not come any sooner.
        const PAUSE: Duration = Duration::from_millis(2);
        if known.is_none() && self.asked_counts.elapsed() >= PAUSE {
            self.asked_counts = Instant::now();
            self.send(Job::Counts);
        }
        known
    }

    fn upload(&mut self, texture: TextureKey, data: &[u8]) {
        self.send(Job::Upload(texture, data.to_vec()));
    }

    fn start(&mut self, target: Target, pixels: Vec<u8>) {
        self.drawn([target], None);
        self.send(Job::Start(target, pixels));
    }

    fn has_target(&self, at: u64) -> bool {
        self.targets.contains_key(&at)
    }

    fn surface(&self, at: u64) -> Option<Kind> {
        let color = self.targets.get(&at).map(|t| t.format.kind());
        color.or_else(|| self.depths.contains(&at).then_some(Kind::Depth))
    }

    fn can_be(&self, at: u64, _: [u32; 2], format: Format) -> bool {
        self.targets.get(&at).is_none_or(|t| is_like(t, format))
    }

    fn can_be_part(&self, at: u64, size: [u32; 2], format: Format) -> bool {
        self.targets.get(&at).is_none_or(|t| is_part_like(t, size, format))
    }

    fn has_surfaces(&self, at: u64, size: u64) -> bool {
        // Programs write many single words, and most cannot be the start of anything.
        const ALIGNMENT: u64 = 64;
        if (at + size.max(1) - 1) / ALIGNMENT * ALIGNMENT < at {
            return false;
        }
        self.targets.range(at..at.saturating_add(size)).next().is_some() || self.depths.range(at..at.saturating_add(size)).next().is_some()
    }

    fn time(&self) -> u64 {
        self.moves.now()
    }

    fn is_still(&self, at: u64, size: u64, time: u64) -> bool {
        self.moves.is_still(at, size, time)
    }

    fn compose(&mut self, texture: TextureKey, parts: &[Part]) {
        self.send(Job::Compose(texture, parts.to_vec()));
    }

    fn written(&mut self, at: u64, size: u64) {
        if self.has_surfaces(at, size) {
            let gone = self.targets.range(at..at + size).map(|t| *t.0).chain(self.depths.range(at..at + size).copied());
            gone.for_each(|at| self.moves.touch(at));
            self.targets.retain(|t, _| !(at..at + size).contains(t));
            self.depths.retain(|t| !(at..at + size).contains(t));
            self.send(Job::Written(at, size));
        }
    }

    fn image(&mut self, at: u64) -> Option<(Image, [u32; 2])> {
        let target = self.screen(at)?;
        let late = Arc::new(Late::default());
        self.send(Job::Image(at, Promise(late.clone())));
        // No more than a picture ahead, or what is seen would lag behind what is pressed.
        // Where a program loads, nothing is pressed, and it only has to get done.
        let is_loading = self.asked.elapsed() > SLOW;
        self.last.retain(|late| late.0.get().is_none());
        let most = if is_loading { MOST_PICTURES } else { 1 };
        while self.last.len() >= most {
            self.last.remove(0).0.wait();
        }
        self.last.push(late.clone());
        self.asked = Instant::now();
        Some((late, [target.width, target.height]))
    }

    fn contents(&mut self, at: u64) -> Option<renegademaxwell::render::Contents> {
        let (answer, answered) = sync_channel(1);
        self.send(Job::Contents(at, answer));
        answered.recv().ok()?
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
