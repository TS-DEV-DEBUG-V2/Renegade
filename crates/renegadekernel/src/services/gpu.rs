// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/gpu.rs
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

//! The GPU at work, on a thread of its own. As on a console, submitting work returns at once, and syncpoints tell when it
//! is done.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use renegadecpu::mem::Memory;
use renegademaxwell::render::{Image, Renderer};
use renegademaxwell::{Channel, Entry, Host};

use super::nv::{Clock, Space};
use crate::alarm::Alarm;

/// Submissions that can wait. The program stops when there are more.
const MOST_WAITING: usize = 512;
pub const SYNCPOINTS: usize = 192;

/// What the GPU drew at an address, with its size. `None` if there is nothing.
pub type Drawn = Option<(Image, [u32; 2])>;

enum Job {
    Renderer(Box<dyn Renderer + Send>),
    Run { channel: usize, space: Arc<Space>, entries: Vec<u64>, increment: Option<u32> },
    Close(usize),
    /// Fetches the picture at an address, once all work before is done.
    Show { ticket: u64, at: u64 },
}

/// What the GPU tells the kernel.
struct Progress {
    syncpoints: [AtomicU32; SYNCPOINTS],
    /// Something happened since the kernel looked.
    news: AtomicBool,
    /// Rings for whoever looks.
    alarm: Arc<Alarm>,
    pictures: Mutex<HashMap<u64, Drawn>>,
    unfinished: AtomicUsize,
    quit: AtomicBool,
}

impl Progress {
    fn increment(&self, id: u32) {
        if let Some(v) = self.syncpoints.get(id as usize) {
            v.fetch_add(1, Ordering::AcqRel);
            self.tell();
        }
    }

    fn tell(&self) {
        if !self.news.swap(true, Ordering::AcqRel) {
            self.alarm.ring();
        }
    }
}

pub struct Gpu {
    progress: Arc<Progress>,
    clock: Clock,
    memory: Option<Arc<Memory>>,
    /// The first one waits here until there is something to do.
    renderer: Option<Box<dyn Renderer + Send>>,
    worker: Option<(SyncSender<Job>, JoinHandle<()>)>,
    tickets: u64,
}

impl Gpu {
    /// `alarm` rings when something is done.
    pub fn new(memory: Option<Arc<Memory>>, alarm: Arc<Alarm>) -> Gpu {
        let progress = Progress {
            syncpoints: [const { AtomicU32::new(0) }; SYNCPOINTS],
            news: AtomicBool::new(false),
            alarm,
            pictures: Mutex::default(),
            unfinished: AtomicUsize::new(0),
            quit: AtomicBool::new(false),
        };
        Gpu { progress: Arc::new(progress), clock: Clock::default(), memory, renderer: None, worker: None, tickets: 0 }
    }

    pub fn set_renderer(&mut self, renderer: Box<dyn Renderer + Send>) {
        if self.worker.is_some() {
            self.send(Job::Renderer(renderer));
        } else {
            self.renderer = Some(renderer);
        }
    }

    fn send(&mut self, job: Job) {
        if self.worker.is_none() {
            let (jobs, waiting) = sync_channel(MOST_WAITING);
            let memory = self.memory.clone().unwrap_or_default();
            let (progress, clock, renderer) = (self.progress.clone(), self.clock, self.renderer.take());
            let work = move || run(waiting, &memory, &progress, clock, renderer);
            let thread = std::thread::Builder::new().name("gpu".into()).spawn(work).expect("the host has threads left");
            self.worker = Some((jobs, thread));
        }
        self.progress.unfinished.fetch_add(1, Ordering::AcqRel);
        let sent = self.worker.as_ref().is_some_and(|w| w.0.send(job).is_ok());
        assert!(sent, "the GPU's thread is gone");
    }

    pub fn submit(&mut self, channel: usize, space: Arc<Space>, entries: Vec<u64>, increment: Option<u32>) {
        self.send(Job::Run { channel, space, entries, increment });
    }

    pub fn close(&mut self, channel: usize) {
        if self.worker.is_some() {
            self.send(Job::Close(channel));
        }
    }

    /// Asks for the picture that will be at an address. `None` if the GPU has never done anything.
    pub fn show(&mut self, at: u64) -> Option<u64> {
        self.worker.as_ref()?;
        self.tickets += 1;
        self.send(Job::Show { ticket: self.tickets, at });
        Some(self.tickets)
    }

    /// The picture that was asked for, or `None` if it is not finished.
    pub fn picture(&self, ticket: u64) -> Option<Drawn> {
        self.progress.pictures.lock().unwrap_or_else(PoisonError::into_inner).remove(&ticket)
    }

    pub fn value(&self, id: u32) -> u32 {
        self.progress.syncpoints.get(id as usize).map_or(0, |v| v.load(Ordering::Acquire))
    }

    pub fn increment(&self, id: u32) {
        self.progress.increment(id);
    }

    /// Whether a syncpoint got to a value, which may have wrapped around.
    pub fn reached(&self, id: u32, value: u32) -> bool {
        self.value(id).wrapping_sub(value) as i32 >= 0
    }

    /// Whether anything happened since the last call.
    pub fn has_news(&self) -> bool {
        self.progress.news.load(Ordering::Relaxed) && self.progress.news.swap(false, Ordering::AcqRel)
    }

    pub fn is_busy(&self) -> bool {
        self.progress.unfinished.load(Ordering::Acquire) != 0
    }

    /// Whether the thread ended when it should not have.
    pub fn is_broken(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.1.is_finished())
    }

    pub fn ticks(&self) -> u64 {
        self.clock.ticks()
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.progress.quit.store(true, Ordering::Release);
        if let Some((jobs, thread)) = self.worker.take() {
            drop(jobs);
            let _ = thread.join();
        }
    }
}

fn run(jobs: Receiver<Job>, memory: &Memory, progress: &Progress, clock: Clock, mut renderer: Option<Box<dyn Renderer + Send>>) {
    renegadelog::threads::set(renegadelog::threads::Role::Commands);
    // With the memory that each one saw last.
    let mut channels: HashMap<usize, (Channel, Arc<Space>)> = HashMap::new();
    for job in jobs {
        match job {
            Job::Renderer(new) => {
                complete(&mut channels, memory, progress, clock, &mut renderer);
                renderer = Some(new);
            }
            Job::Run { channel, space, entries, increment } => {
                let known = channels.entry(channel).or_insert_with(|| (Channel::default(), space.clone()));
                known.1 = space.clone();
                let channel = &mut known.0;
                let mut bus = Bus { memory, space: &space, progress, clock, renderer: &mut renderer };
                for entry in entries {
                    if progress.quit.load(Ordering::Relaxed) {
                        return;
                    }
                    channel.run(&mut bus, Entry::from(entry));
                }
                if let Some(id) = increment {
                    channel.end(&mut bus, id);
                }
            }
            Job::Close(channel) => {
                complete(&mut channels, memory, progress, clock, &mut renderer);
                channels.remove(&channel);
            }
            Job::Show { ticket, at } => {
                let drawn = renderer.as_mut().and_then(|r| r.image(at));
                progress.pictures.lock().unwrap_or_else(PoisonError::into_inner).insert(ticket, drawn);
            }
        }
        // With nothing else to do there is time to wait.
        if progress.unfinished.load(Ordering::Acquire) == 1 {
            complete(&mut channels, memory, progress, clock, &mut renderer);
        }
        progress.unfinished.fetch_sub(1, Ordering::AcqRel);
        progress.tell();
    }
}

/// Waits for what the channels have not told their programs yet.
fn complete(
    channels: &mut HashMap<usize, (Channel, Arc<Space>)>,
    memory: &Memory,
    progress: &Progress,
    clock: Clock,
    renderer: &mut Option<Box<dyn Renderer + Send>>,
) {
    for (channel, space) in channels.values_mut().filter(|c| c.0.is_waiting()) {
        channel.complete(&mut Bus { memory, space, progress, clock, renderer });
    }
}

/// The rest of the system during a submission.
struct Bus<'a> {
    memory: &'a Memory,
    space: &'a Space,
    progress: &'a Progress,
    clock: Clock,
    renderer: &'a mut Option<Box<dyn Renderer + Send>>,
}

impl Bus<'_> {
    /// Where a range is in guest memory, if it is in one piece.
    fn piece(&self, at: u64, size: usize) -> Option<u64> {
        let mut start = None;
        let whole = self.space.walk(at, size, |from, done, _| from == *start.get_or_insert(from) + done as u64);
        start.filter(|_| whole)
    }
}

impl Host for Bus<'_> {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.space.walk(at, out.len(), |from, to, len| self.memory.read_bytes(from, &mut out[to..to + len]).is_ok())
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        self.space.walk(at, data.len(), |to, from, len| {
            if let Some(renderer) = self.renderer {
                renderer.written(to, len as u64);
            }
            self.memory.write_forced(to, &data[from..from + len]).is_ok()
        })
    }

    fn increment_syncpoint(&mut self, id: u32) {
        self.progress.increment(id);
    }

    fn time(&self) -> u64 {
        // Games lower their resolution when drawing seems to take long, which does not help this computer: most of the
        // time goes into other things than pixels.
        const FASTER: u64 = 256;
        self.clock.ticks() / FASTER
    }

    fn locate(&self, at: u64) -> Option<u64> {
        let mut found = None;
        self.space.walk(at, 1, |to, _, _| {
            found = Some(to);
            true
        });
        found
    }

    fn watch(&mut self, at: u64, size: usize) -> Option<u64> {
        self.memory.watch(self.piece(at, size)?, size as u64)
    }

    fn unchanged(&self, at: u64, size: usize, watch: Option<u64>) -> bool {
        watch.is_some_and(|watch| self.piece(at, size).is_some_and(|from| self.memory.unchanged(from, size as u64, watch)))
    }

    fn renderer(&mut self) -> Option<&mut dyn Renderer> {
        match self.renderer {
            Some(renderer) => Some(renderer.as_mut()),
            None => None,
        }
    }
}
