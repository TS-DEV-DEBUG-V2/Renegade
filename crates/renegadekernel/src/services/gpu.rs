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
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use renegadecpu::mem::Memory;
use renegademaxwell::render::{Image, Renderer};
use renegademaxwell::{Channel, Host, Orders, Past, Reader, Watch};

use super::commands;
use super::near::Near;
use super::nv::{Clock, Space};
use super::pace::{Pace, Turn};
use super::written::Written;
use crate::alarm::Alarm;

/// Submissions that can wait. The program stops when there are more.
const MOST_WAITING: usize = 512;
/// Parts of them that can be read before they are done.
const MOST_READ: usize = 64;
pub const SYNCPOINTS: usize = 192;

/// What the GPU drew at an address, with its size. `None` if there is nothing.
pub type Drawn = Option<(Image, [u32; 2])>;

/// A picture that the program finished.
pub enum Finished {
    Drawn(Drawn),
    /// It was left out, and the one before stays.
    LeftOut,
}

/// Everything that the GPU knows about its channels.
#[derive(Default)]
pub(crate) struct Stand {
    pub readers: HashMap<usize, Reader>,
    channels: HashMap<usize, (Past, Arc<Space>)>,
}

pub(super) enum Job {
    Renderer(Box<dyn Renderer + Send>),
    Run { channel: usize, space: Arc<Space>, entries: Vec<u64>, increment: Option<u32> },
    /// The same once it was read, maybe only a part of it. `end` is there for the last one.
    Follow { channel: usize, space: Arc<Space>, orders: Orders, end: Option<Option<u32>> },
    Close(usize),
    /// Goes on when a syncpoint has a value.
    Wait(u32, u32),
    /// Gives a copy of what the GPU knows. The first thread adds its part.
    Keep(Option<HashMap<usize, Reader>>, SyncSender<Stand>),
    /// Goes back to it, and tells when that is done.
    GoBack(Arc<Stand>, SyncSender<()>),
    /// Somebody is about to touch part of guest memory, and waits for its contents.
    Look(u64, u64, SyncSender<()>),
    /// Fetches the picture at an address, once all work before is done.
    Show { ticket: u64, at: u64, turn: Turn },
}

/// What the GPU tells the kernel.
pub(super) struct Progress {
    syncpoints: [AtomicU32; SYNCPOINTS],
    /// Something happened since the kernel looked.
    news: AtomicBool,
    /// Rings for whoever looks.
    alarm: Arc<Alarm>,
    pictures: Mutex<HashMap<u64, Finished>>,
    unfinished: AtomicUsize,
    /// Syncpoints of films, which the GPU can wait for because others increment them.
    films: [AtomicBool; SYNCPOINTS],
    /// Rings when a film has a new picture.
    film_done: (Mutex<()>, Condvar),
    pub quit: AtomicBool,
    /// Where the GPU wrote itself. Only its own thread uses this.
    written: Written,
}

impl Progress {
    fn increment(&self, id: u32) {
        if let Some(v) = self.syncpoints.get(id as usize) {
            v.fetch_add(1, Ordering::AcqRel);
            self.tell();
        }
    }

    /// Says that work for a film is done, after its results are in memory.
    pub fn finish_film(&self, points: &[(u32, u32)]) {
        let lock = self.film_done.0.lock().unwrap_or_else(PoisonError::into_inner);
        for &(id, times) in points {
            if let Some(v) = self.syncpoints.get(id as usize) {
                v.fetch_add(times, Ordering::AcqRel);
            }
        }
        drop(lock);
        self.film_done.1.notify_all();
        self.tell();
    }

    /// Waits for the picture of a film. Nothing else is ever late.
    fn wait_for_film(&self, id: u32, value: u32) {
        /// Programs that wait for what nobody sent go on after this.
        const MOST: Duration = Duration::from_millis(500);
        const LOOK: Duration = Duration::from_millis(20);
        let Some(point) = self.syncpoints.get(id as usize) else { return };
        if !self.films[id as usize].load(Ordering::Relaxed) {
            return;
        }
        let is_late = || (point.load(Ordering::Acquire).wrapping_sub(value) as i32) < 0;
        let start = Instant::now();
        let mut lock = self.film_done.0.lock().unwrap_or_else(PoisonError::into_inner);
        while is_late() && start.elapsed() < MOST && !self.quit.load(Ordering::Relaxed) {
            lock = self.film_done.1.wait_timeout(lock, LOOK).unwrap_or_else(PoisonError::into_inner).0;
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
    /// The thread that reads, and the one that does the work.
    worker: Option<(SyncSender<Job>, [JoinHandle<()>; 2])>,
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
            films: [const { AtomicBool::new(false) }; SYNCPOINTS],
            film_done: Default::default(),
            quit: AtomicBool::new(false),
            written: Written::default(),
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

    pub(super) fn send(&mut self, job: Job) {
        if self.worker.is_none() {
            let (jobs, waiting) = sync_channel(MOST_WAITING);
            let memory = self.memory.get_or_insert_with(Default::default).clone();
            let (progress, clock, renderer) = (self.progress.clone(), self.clock, self.renderer.take());
            let (next, orders) = sync_channel(MOST_READ);
            let own = memory.clone();
            let (own_memory, own_progress) = (memory.clone(), progress.clone());
            let read = move || commands::read(waiting, next, &own_memory, &own_progress);
            let work = move || run(orders, &memory, &progress, clock, renderer);
            let start = |name: &str, work: Box<dyn FnOnce() + Send>| {
                std::thread::Builder::new().name(name.into()).spawn(work).expect("the host has threads left")
            };
            let (caller, progress) = (jobs.clone(), self.progress.clone());
            own.set_call(Some(Arc::new(move |at, size| {
                // It comes after everything that the program had the GPU do before.
                let (done, waits) = sync_channel(1);
                progress.unfinished.fetch_add(1, Ordering::AcqRel);
                if caller.send(Job::Look(at, at + size, done)).is_ok() {
                    let _ = waits.recv();
                }
            })));
            self.worker = Some((jobs, [start("commands", Box::new(read)), start("gpu", Box::new(work))]));
        }
        self.progress.unfinished.fetch_add(1, Ordering::AcqRel);
        let sent = self.worker.as_ref().is_some_and(|w| w.0.send(job).is_ok());
        assert!(sent, "the GPU's thread is gone");
    }

    pub fn submit(&mut self, channel: usize, space: Arc<Space>, entries: Vec<u64>, increment: Option<u32>) {
        self.send(Job::Run { channel, space, entries, increment });
    }

    /// Has everything after this wait for a film's picture.
    pub fn wait(&mut self, id: u32, value: u32) {
        let is_film = self.progress.films.get(id as usize).is_some_and(|f| f.load(Ordering::Relaxed));
        if is_film && !self.reached(id, value) {
            self.send(Job::Wait(id, value));
        }
    }

    pub(super) fn set_film(&self, id: u32, is_film: bool) {
        if let Some(film) = self.progress.films.get(id as usize) {
            film.store(is_film, Ordering::Relaxed);
        }
    }

    /// What others need to work on guest memory and to tell that they did.
    pub(super) fn share(&mut self) -> (Arc<Memory>, Arc<Progress>) {
        (self.memory.get_or_insert_with(Default::default).clone(), self.progress.clone())
    }

    pub fn close(&mut self, channel: usize) {
        if self.worker.is_some() {
            self.send(Job::Close(channel));
        }
    }

    /// Asks for the picture that will be at an address. `None` if the GPU has never done anything.
    pub fn show(&mut self, at: u64, turn: Turn) -> Option<u64> {
        self.worker.as_ref()?;
        self.tickets += 1;
        self.send(Job::Show { ticket: self.tickets, at, turn });
        Some(self.tickets)
    }

    /// The picture that was asked for, or `None` if it is not finished.
    pub fn picture(&self, ticket: u64) -> Option<Finished> {
        self.progress.pictures.lock().unwrap_or_else(PoisonError::into_inner).remove(&ticket)
    }

    /// Whether the picture that was asked for is finished and was not drawn. It is forgotten then.
    pub fn is_left_out(&self, ticket: u64) -> bool {
        let mut pictures = self.progress.pictures.lock().unwrap_or_else(PoisonError::into_inner);
        let is = matches!(pictures.get(&ticket), Some(Finished::LeftOut));
        if is {
            pictures.remove(&ticket);
        }
        is
    }

    pub fn value(&self, id: u32) -> u32 {
        self.progress.syncpoints.get(id as usize).map_or(0, |v| v.load(Ordering::Acquire))
    }

    pub fn increment(&self, id: u32) {
        self.progress.increment(id);
    }

    /// Sets all syncpoints, while nothing waits for them.
    pub(super) fn set_values(&self, values: &[u32]) {
        self.progress.syncpoints.iter().zip(values).for_each(|(v, &new)| v.store(new, Ordering::Release));
    }

    /// The number of a picture that is there already.
    pub(super) fn finished_ticket(&mut self, picture: Finished) -> u64 {
        self.tickets += 1;
        self.progress.pictures.lock().unwrap_or_else(PoisonError::into_inner).insert(self.tickets, picture);
        self.tickets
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
        self.worker.as_ref().is_some_and(|w| w.1.iter().any(|t| t.is_finished()))
    }

    pub fn ticks(&self) -> u64 {
        self.clock.ticks()
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.progress.quit.store(true, Ordering::Release);
        if let Some((jobs, threads)) = self.worker.take() {
            if let Some(memory) = &self.memory {
                memory.set_call(None);
            }
            drop(jobs);
            for thread in threads {
                let _ = thread.join();
            }
        }
    }
}

fn run(jobs: Receiver<Job>, memory: &Memory, progress: &Progress, clock: Clock, mut renderer: Option<Box<dyn Renderer + Send>>) {
    renegadelog::threads::set(renegadelog::threads::Role::Commands);
    // With the memory that each one saw last.
    let mut channels: HashMap<usize, (Channel, Arc<Space>)> = HashMap::new();
    let (mut pace, mut picture) = (Pace::default(), (1, false));
    let near = Near::default();
    for job in jobs {
        match job {
            Job::Renderer(new) => {
                complete(&mut channels, memory, progress, clock, &mut renderer, &near);
                renderer = Some(new);
            }
            Job::Run { .. } => unreachable!("the other thread read it"),
            Job::Follow { channel, space, orders, end } => {
                let known = channels.entry(channel).or_insert_with(|| (Channel::default(), space.clone()));
                known.1 = space.clone();
                let channel = &mut known.0;
                let mut bus = Bus { memory, space: &space, progress, clock, renderer: &mut renderer, picture, near: near.of(&space) };
                if progress.quit.load(Ordering::Relaxed) {
                    return;
                }
                channel.follow(&mut bus, &orders);
                // More of it is on its way otherwise.
                let Some(increment) = end else { continue };
                if let Some(id) = increment {
                    channel.end(&mut bus, id);
                }
            }
            Job::Look(from, to, done) => {
                for (channel, space) in channels.values_mut() {
                    let mut bus = Bus { memory, space, progress, clock, renderer: &mut renderer, picture, near: near.of(space) };
                    channel.look(&mut bus, from, to);
                }
                memory.wake(from, to - from);
                let _ = done.send(());
            }
            Job::Wait(id, value) => progress.wait_for_film(id, value),
            Job::Close(channel) => {
                if let Some((channel, space)) = channels.get_mut(&channel) {
                    channel.finish(&mut Bus { memory, space, progress, clock, renderer: &mut renderer, picture, near: near.of(space) });
                }
                complete(&mut channels, memory, progress, clock, &mut renderer, &near);
                channels.remove(&channel);
            }
            Job::Keep(readers, done) => {
                let mut stand = Stand { readers: readers.unwrap_or_default(), channels: HashMap::new() };
                for (&number, (channel, space)) in &mut channels {
                    let mut bus = Bus { memory, space, progress, clock, renderer: &mut renderer, picture, near: near.of(space) };
                    stand.channels.insert(number, (channel.keep(&mut bus), space.clone()));
                }
                let _ = done.send(stand);
            }
            Job::GoBack(stand, done) => {
                for (number, (_, space)) in &stand.channels {
                    channels.entry(*number).or_insert_with(|| (Channel::default(), space.clone()));
                }
                for (number, (channel, space)) in &mut channels {
                    let mut bus = Bus { memory, space, progress, clock, renderer: &mut renderer, picture, near: near.of(space) };
                    let to = stand.channels.get(number);
                    channel.go_back(&mut bus, to.map(|t| &t.0));
                    if let Some((_, old)) = to {
                        *space = old.clone();
                    }
                }
                let _ = done.send(());
            }
            Job::Show { ticket, at, turn } => {
                let finished = match picture.1 {
                    true => Finished::LeftOut,
                    false => Finished::Drawn(renderer.as_mut().and_then(|r| r.image(at))),
                };
                progress.pictures.lock().unwrap_or_else(PoisonError::into_inner).insert(ticket, finished);
                picture = (picture.0 + 1, pace.next(Instant::now(), turn));
            }
        }
        // With nothing else to do there is time to wait.
        let has_work = || progress.unfinished.load(Ordering::Acquire) != 1 || progress.quit.load(Ordering::Relaxed);
        for (channel, space) in channels.values_mut().filter(|c| c.0.is_waiting()) {
            channel.complete_until(&mut Bus { memory, space, progress, clock, renderer: &mut renderer, picture, near: near.of(space) }, &has_work);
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
    near: &Near,
) {
    for (channel, space) in channels.values_mut().filter(|c| c.0.is_waiting()) {
        channel.complete(&mut Bus { memory, space, progress, clock, renderer, picture: (0, false), near: near.of(space) });
    }
}

/// The rest of the system for a test that only looks at memory.
#[cfg(test)]
pub(super) fn with_bus<T>(memory: &Memory, space: &Arc<Space>, test: impl FnOnce(&mut dyn Host) -> T) -> T {
    let gpu = Gpu::new(None, Arc::new(Alarm::new()));
    let near = Near::default();
    let (progress, near) = (&gpu.progress, near.of(space));
    test(&mut Bus { memory, space, progress, clock: gpu.clock, renderer: &mut None, picture: (0, false), near })
}

/// The rest of the system during a submission.
struct Bus<'a> {
    memory: &'a Memory,
    space: &'a Space,
    progress: &'a Progress,
    clock: Clock,
    renderer: &'a mut Option<Box<dyn Renderer + Send>>,
    /// Its number, and whether it is left out.
    picture: (u64, bool),
    near: &'a Near,
}

impl Bus<'_> {
    fn put(&mut self, to: u64, data: &[u8]) -> bool {
        self.progress.written.add(to, data.len() as u64);
        if let Some(renderer) = self.renderer {
            renderer.written(to, data.len() as u64);
        }
        self.memory.write_behind(to, data).is_ok()
    }

    /// Calls `each` for every part of a range, see `Space::walk`.
    #[inline]
    fn walk(&self, at: u64, size: usize, mut each: impl FnMut(u64, usize, usize) -> bool) -> bool {
        if let Some(from) = self.near.find(at, size as u64) {
            return size == 0 || each(from, 0, size);
        }
        let Some((start, end, to)) = self.space.mapping(at) else { return size == 0 };
        self.near.add(at, start, end, to);
        if at + size as u64 <= end {
            return size == 0 || each(to + (at - start), 0, size);
        }
        self.space.walk(at, size, each)
    }

    /// Where a range is in guest memory, if it is in one piece.
    fn piece(&self, at: u64, size: usize) -> Option<u64> {
        if let Some(from) = self.near.find(at, size as u64).filter(|_| size != 0) {
            return Some(from);
        }
        let mut start = None;
        let whole = self.walk(at, size, |from, done, _| from == *start.get_or_insert(from) + done as u64);
        start.filter(|_| whole)
    }
}

impl Host for Bus<'_> {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.walk(at, out.len(), |from, to, len| self.memory.read_behind(from, &mut out[to..to + len]).is_ok())
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        if let Some(to) = self.near.find(at, data.len() as u64) {
            return self.put(to, data);
        }
        let mut parts = Vec::new();
        let is_mapped = self.walk(at, data.len(), |to, from, len| {
            parts.push((to, from, len));
            true
        });
        parts.into_iter().all(|(to, from, len)| self.put(to, &data[from..from + len])) && is_mapped
    }

    fn write_constants(&mut self, at: u64, data: &[u8]) -> bool {
        const MOST: usize = 0x200;
        let mut now = [0; MOST];
        if let (Some(now), Some(to)) = (now.get_mut(..data.len()), self.piece(at, data.len())) {
            if self.memory.read_behind(to, now).is_ok() && *now == *data {
                // Something may be drawn there, which is over now.
                if let Some(renderer) = self.renderer {
                    renderer.written(to, data.len() as u64);
                }
                return true;
            }
        }
        self.write(at, data)
    }

    fn increment_syncpoint(&mut self, id: u32) {
        self.progress.increment(id);
    }

    fn wait_for_syncpoint(&mut self, id: u32, value: u32) {
        self.progress.wait_for_film(id, value);
    }

    fn time(&self) -> u64 {
        // Games lower their resolution when drawing seems to take long, which does not help this computer: most of the
        // time goes into other things than pixels.
        const FASTER: u64 = 256;
        self.clock.ticks() / FASTER
    }

    fn locate(&self, at: u64) -> Option<u64> {
        let mut found = None;
        self.walk(at, 1, |to, _, _| {
            found = Some(to);
            true
        });
        found
    }

    fn watch(&mut self, at: u64, size: usize) -> Option<Watch> {
        let from = self.piece(at, size)?;
        Some((from, self.memory.watch(from, size as u64)?))
    }

    fn unchanged(&self, at: u64, size: usize, watch: Option<Watch>) -> bool {
        let Some((place, number)) = watch else { return false };
        self.piece(at, size) == Some(place) && self.memory.unchanged(place, size as u64, number)
    }

    fn writes(&self) -> u64 {
        self.progress.written.count()
    }

    fn unwritten(&self, at: u64, size: usize, since: u64) -> bool {
        self.piece(at, size).is_some_and(|from| !self.progress.written.may_touch(from, size as u64, since))
    }

    fn sleep(&mut self, at: u64, size: usize, is_coming: bool) -> bool {
        self.piece(at, size).is_some_and(|from| self.memory.sleep(from, size as u64, is_coming))
    }

    fn listen(&mut self, at: u64, size: usize) {
        if let Some(from) = self.piece(at, size) {
            self.memory.listen(from, size as u64);
        }
    }

    fn touched(&mut self) -> Vec<u64> {
        self.memory.touched()
    }

    fn write_result(&mut self, at: u64, data: &[u8]) -> bool {
        // Those in several pieces never sleep.
        let Some(to) = self.piece(at, data.len()) else { return self.write(at, data) };
        self.progress.written.add(to, data.len() as u64);
        if let Some(renderer) = self.renderer {
            renderer.written(to, data.len() as u64);
        }
        self.memory.write_result(to, data).is_ok()
    }

    fn is_back(&mut self, at: u64, size: usize) {
        if let Some(from) = self.piece(at, size) {
            self.memory.is_back(from, size as u64);
        }
    }

    fn picture(&self) -> (u64, bool) {
        self.picture
    }

    fn renderer(&mut self) -> Option<&mut dyn Renderer> {
        match self.renderer {
            Some(renderer) => Some(renderer.as_mut()),
            None => None,
        }
    }
}
