// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/builder.rs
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

//! Builds pipelines on threads of its own. Building starts when a draw is announced, which is long before it is sent
//! to the host, and only what is not ready by then is waited for. So nothing is ever missing in a picture.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use renegademaxwell::render::{Compare, Format, State, Stencil};
use renegademaxwell::shader::Program;
use serde::{Deserialize, Serialize};

use super::cache::Cache;
use super::finished::Finished;
use super::origins::Origins;
use super::ready::{self, Modules, Ready, Stage};
use super::waiting::{Need, Waiting};
use super::{create_pipeline, layouts, progress};

/// Everything that a pipeline is made of, apart from its program.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(super) enum Recipe {
    Draw(DrawRecipe),
    Job,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(super) struct DrawRecipe {
    pub state: State,
    pub formats: Vec<Option<Format>>,
    pub depth: Option<(Compare, bool, Option<Stencil>)>,
    /// Which attributes are new for each instance.
    pub instanced: u32,
}

pub(super) enum Built {
    /// With what it gets bound, unless the host found that out.
    Draw(wgpu::RenderPipeline, Option<layouts::Layouts>),
    Job(wgpu::ComputePipeline, Option<layouts::Layouts>),
}

/// A pipeline that is there now or later.
pub(super) struct Slot {
    program: Arc<Program>,
    /// Hash of the program.
    number: u64,
    recipe: Recipe,
    is_taken: AtomicBool,
    /// Whether the code of the guest was kept.
    is_kept: AtomicBool,
    /// `None` inside if the host does not take it.
    built: OnceLock<Option<Built>>,
}

impl Slot {
    pub(super) fn program(&self) -> &Program {
        &self.program
    }

    pub(super) fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    /// Whether it looks at the depth buffer, like things in a room do.
    pub(super) fn has_depth(&self) -> bool {
        matches!(&self.recipe, Recipe::Draw(recipe) if recipe.depth.is_some())
    }
}

#[derive(Default)]
struct Queue {
    slots: Mutex<Waiting<Arc<Slot>>>,
    news: Condvar,
    /// How many threads are at work.
    working: AtomicUsize,
    is_closed: AtomicBool,
}

/// What the threads need.
struct Shared {
    device: wgpu::Device,
    depth_format: wgpu::TextureFormat,
    queue: Queue,
    cache: Option<Cache>,
    origins: Option<Origins>,
    finished: Finished,
    ready: Option<Ready>,
    built: AtomicUsize,
}

pub struct Builder {
    shared: Arc<Shared>,
    /// Programs by their address, with their hash. As they stay here, no other one can get the same address.
    programs: Mutex<HashMap<usize, (Arc<Program>, u64)>>,
    slots: Mutex<HashMap<(u64, Recipe), Arc<Slot>>>,
}

impl Builder {
    pub fn new(device: wgpu::Device) -> Arc<Builder> {
        Builder::with(device, None, None, None)
    }

    /// One that remembers what it builds in this file, and starts to build what is already in it.
    pub fn open(device: wgpu::Device, file: &Path) -> Arc<Builder> {
        progress::begin();
        super::compiled::keep_in(beside(file, ".dxil"));
        let (cache, mut known) = Cache::open(file);
        let (origins, old) = Origins::open(&beside(file, ".code")).unzip();
        // Another version translated it, or it was deleted. Everything can be made again.
        if let Some(old) = old.filter(|old| old.len() > known.len()) {
            let start = Instant::now();
            known.extend(old.translate(threads()));
            renegadelog::info!(Shader, "Translated the shaders of the game again in {} ms", start.elapsed().as_millis());
        }
        // Large ones can take longer than all others together, so they start first.
        known.sort_by_key(|(program, _)| std::cmp::Reverse(program.wgsl.len()));
        let builder = Builder::with(device, cache, origins, Some(file));
        for (program, recipe) in known {
            builder.ask(&program, recipe, Need::Known);
        }
        builder
    }

    fn with(device: wgpu::Device, cache: Option<Cache>, origins: Option<Origins>, file: Option<&Path>) -> Arc<Builder> {
        let precise = device.features().contains(wgpu::Features::DEPTH32FLOAT_STENCIL8);
        let depth_format =
            if precise { wgpu::TextureFormat::Depth32FloatStencil8 } else { wgpu::TextureFormat::Depth24PlusStencil8 };
        let finished = Finished::open(&device, file);
        let ready = file.and_then(|file| Ready::open(&device, |ending| beside(file, ending)));
        let (queue, built) = (Queue::default(), AtomicUsize::new(0));
        let shared = Shared { device, depth_format, queue, cache, origins, finished, ready, built };
        let shared = Arc::new(shared);
        // The guest and the renderer need the others.
        for _ in 0..(threads() * 3 / 4).clamp(1, 12) {
            let shared = shared.clone();
            let work = move || {
                renegadelog::threads::set(renegadelog::threads::Role::Background);
                while let Some(slot) = shared.queue.wait() {
                    shared.build(&slot);
                    shared.queue.working.fetch_sub(1, Ordering::Relaxed);
                    // Now and then, as nobody knows whether there is a proper end.
                    const SOME: usize = 24;
                    if shared.queue.is_empty() {
                        shared.finished.keep(SOME);
                    }
                }
            };
            // Without any thread, whoever needs a pipeline builds it.
            let _ = std::thread::Builder::new().name("pipelines".into()).spawn(work);
        }
        Arc::new(Builder { shared, programs: Mutex::default(), slots: Mutex::default() })
    }

    pub(super) fn depth_format(&self) -> wgpu::TextureFormat {
        self.shared.depth_format
    }

    fn number(&self, program: &Arc<Program>) -> u64 {
        let make = || (program.clone(), hash(program));
        self.programs.lock().unwrap().entry(Arc::as_ptr(program) as usize).or_insert_with(make).1
    }

    /// Has a pipeline built, unless it is already known.
    pub(super) fn request(&self, program: &Arc<Program>, recipe: Recipe) -> Arc<Slot> {
        let slot = self.ask(program, recipe, Need::New);
        if let (Some(origins), Some(origin)) = (&self.shared.origins, &program.origin) {
            if !slot.is_kept.swap(true, Ordering::Relaxed) {
                origins.add(origin, &slot.recipe);
            }
        }
        slot
    }

    fn ask(&self, program: &Arc<Program>, recipe: Recipe, need: Need) -> Arc<Slot> {
        let number = self.number(program);
        let mut slots = self.slots.lock().unwrap();
        if let Some(known) = slots.get(&(number, recipe.clone())) {
            return known.clone();
        }
        let slot = Arc::new(Slot {
            program: program.clone(),
            number,
            recipe: recipe.clone(),
            is_taken: AtomicBool::new(false),
            is_kept: AtomicBool::new(false),
            built: OnceLock::new(),
        });
        slots.insert((number, recipe), slot.clone());
        progress::wanted();
        self.shared.queue.slots.lock().unwrap().add(slot.clone(), need);
        self.shared.queue.news.notify_one();
        slot
    }

    /// Whether it would take time to get it.
    pub(super) fn is_missing(&self, slot: &Slot) -> bool {
        slot.built.get().is_none()
    }

    /// Has it built before all others, as a picture waits for it.
    pub(super) fn hurry(&self, slot: &Slot) {
        if !slot.is_taken.load(Ordering::Relaxed) {
            self.shared.queue.slots.lock().unwrap().hurry(|other| std::ptr::eq(&**other, slot));
        }
    }

    /// The pipeline, for which this may have to wait.
    pub(super) fn get<'a>(&self, slot: &'a Slot) -> Option<&'a Built> {
        if let Some(built) = slot.built.get() {
            return built.as_ref();
        }
        let start = Instant::now();
        // It may still be behind others in the queue.
        self.shared.build(slot);
        let built = slot.built.wait().as_ref();
        renegadelog::debug!(Gpu, "Waited {:.1} ms for a pipeline", start.elapsed().as_secs_f64() * 1000.0);
        built
    }

    /// Builds everything that was asked for, with all threads that the host has. Tells how many of how many are done
    /// until that is all, or until `tell` returns `false`.
    pub fn finish(&self, mut tell: impl FnMut(usize, usize) -> bool) {
        const OFTEN: Duration = Duration::from_millis(15);
        let all: Vec<_> = self.slots.lock().unwrap().values().cloned().collect();
        let is_cancelled = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..threads().saturating_sub(1).max(1) {
                scope.spawn(|| {
                    while let Some(slot) = self.shared.queue.next().filter(|_| !is_cancelled.load(Ordering::Relaxed)) {
                        self.shared.build(&slot);
                    }
                });
            }
            loop {
                let done = all.iter().filter(|s| s.built.get().is_some()).count();
                if !tell(done, all.len()) {
                    return is_cancelled.store(true, Ordering::Relaxed);
                }
                if done == all.len() {
                    return;
                }
                std::thread::sleep(OFTEN);
            }
        });
        self.shared.finished.keep(1);
    }

}

impl Drop for Builder {
    fn drop(&mut self) {
        // Under the lock, so that no thread misses it just before it waits.
        let mut slots = self.shared.queue.slots.lock().unwrap();
        slots.clear();
        self.shared.queue.is_closed.store(true, Ordering::Relaxed);
        self.shared.queue.news.notify_all();
        drop(slots);
        // No thread should be in the driver when the program ends.
        const LONGEST: Duration = Duration::from_secs(3);
        let start = Instant::now();
        while self.shared.queue.working.load(Ordering::Relaxed) != 0 && start.elapsed() < LONGEST {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.shared.finished.keep(1);
    }
}

impl Queue {
    fn is_empty(&self) -> bool {
        self.slots.lock().unwrap().is_empty()
    }

    fn next(&self) -> Option<Arc<Slot>> {
        self.slots.lock().unwrap().next()
    }

    /// Waits for the next one. `None` once there will never be another one.
    fn wait(&self) -> Option<Arc<Slot>> {
        let mut slots = self.slots.lock().unwrap();
        loop {
            if self.is_closed.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(slot) = slots.next() {
                self.working.fetch_add(1, Ordering::Relaxed);
                return Some(slot);
            }
            slots = self.news.wait(slots).unwrap();
        }
    }
}

/// Makes sure that nobody waits for ever, even if building crashes.
struct Always<'a>(&'a Slot);

impl Drop for Always<'_> {
    fn drop(&mut self) {
        let _ = self.0.built.set(None);
    }
}

impl Shared {
    /// Builds it, unless another thread does.
    fn build(&self, slot: &Slot) {
        if slot.is_taken.swap(true, Ordering::AcqRel) {
            return;
        }
        let _always = Always(slot);
        let program = &*slot.program;
        let start = Instant::now();
        let finished = self.finished.cache.as_ref();
        let layout = match slot.recipe {
            Recipe::Draw(_) => layouts::layout(&self.device, program, wgpu::ShaderStages::VERTEX_FRAGMENT),
            Recipe::Job => layouts::layout(&self.device, program, wgpu::ShaderStages::COMPUTE),
        };
        let make = |modules: &Modules| match &slot.recipe {
            Recipe::Draw(recipe) => {
                let pipeline =
                    create_pipeline(&self.device, program, recipe, self.depth_format, layout.as_ref(), finished, modules);
                Built::Draw(pipeline, layout.clone())
            }
            Recipe::Job => Built::Job(create_job(&self.device, layout.as_ref(), finished, modules), layout.clone()),
        };
        // Only the text tells the host what gets bound, if there is no layout.
        let ready = self.ready.as_ref().filter(|_| layout.is_some());
        let again = ready.and_then(|r| r.find(program)).and_then(|code| {
            let (built, error) = catch(|| make(&Modules::from_code(&self.device, &code)));
            error.is_none().then_some(built)
        });
        let (built, error) = match again {
            Some(built) => (built, None),
            None => {
                let ((built, code), error) = catch(|| ready::watch(|| make(&Modules::from_text(&self.device, program))));
                if let Some(ready) = ready.filter(|_| error.is_none()) {
                    ready.keep(program, &code);
                }
                (built, error)
            }
        };
        let number = self.built.fetch_add(1, Ordering::Relaxed) + 1;
        renegadelog::counts::PIPELINES.add(1);
        progress::built(start.elapsed().as_secs_f32() * 1000.0);
        match error {
            None => {
                let took = start.elapsed().as_secs_f64() * 1000.0;
                renegadelog::debug!(Gpu, "Built pipeline {number} in {took:.1} ms");
                self.finished.add();
                if let Some(cache) = &self.cache {
                    cache.add(slot.number, program, &slot.recipe);
                }
                let _ = slot.built.set(Some(built));
            }
            Some(error) => {
                renegadelog::error!(Shader, "The host does not take a translated shader: {error}\n{}", program.wgsl);
                let _ = slot.built.set(None);
            }
        }
    }
}

pub(super) fn create_job(
    device: &wgpu::Device,
    layout: Option<&layouts::Layouts>,
    cache: Option<&wgpu::PipelineCache>,
    modules: &Modules,
) -> wgpu::ComputePipeline {
    let layout = layout.map(|layout| layouts::pipeline(device, layout));
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("job"),
        layout: layout.as_ref(),
        module: modules.of(Stage::Compute),
        entry_point: Some("compute"),
        compilation_options: Default::default(),
        cache,
    })
}

/// A file with the same name and something more.
fn beside(file: &Path, more: &str) -> std::path::PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(more);
    name.into()
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get())
}

pub(super) fn hash(program: &Program) -> u64 {
    let mut hasher = DefaultHasher::new();
    (&program.wgsl, &program.attributes, program.colors).hash(&mut hasher);
    hasher.finish()
}

thread_local! {
    /// The first error since this thread started to catch them. wgpu's own scopes are the same for all threads.
    static CAUGHT: RefCell<Option<Option<String>>> = const { RefCell::new(None) };
}

/// Also tells what the host did not like about it.
fn catch<T>(work: impl FnOnce() -> T) -> (T, Option<String>) {
    CAUGHT.set(Some(None));
    let done = work();
    (done, CAUGHT.take().flatten())
}

/// Takes an error of the host if this thread is catching them.
pub(super) fn takes(error: &wgpu::Error) -> bool {
    CAUGHT.with_borrow_mut(|caught| match caught {
        Some(first) => {
            first.get_or_insert_with(|| error.to_string());
            true
        }
        None => false,
    })
}
