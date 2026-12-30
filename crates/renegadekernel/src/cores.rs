// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/cores.rs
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

//! The console's cores, each on a thread of the host.
//!
//! Guest code runs side by side. Everything that the kernel does, supervisor calls and services included, happens with one
//! lock held, so none of that has to care about other threads. Each worker takes turns with the guest threads of its core,
//! or of several cores where the host has few. They only work while `Process::run` does, so its caller can use the process
//! as if there were only one thread.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use renegadecpu::Cpu;

use crate::alarm::Alarm;
use crate::{cycles, idle, End, Engine, Process, State, CORES, LOOK_AGAIN};

/// Something that a call still has to do before its thread goes on, and that needs nothing from the kernel.
pub(crate) type Errand = Box<dyn FnOnce() + Send>;

/// How many threads of the host may run guest code, for processes that start from now on.
pub static MOST_WORKERS: AtomicUsize = AtomicUsize::new(CORES as usize);

/// How many workers this computer has room for, with the GPU's threads and the window next to them.
fn room() -> usize {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    threads.saturating_sub(2).min(MOST_WORKERS.load(Ordering::Relaxed)).clamp(1, CORES as usize)
}

/// A process that workers may use for one round.
#[derive(Clone, Copy)]
struct Loan(*mut Process);

// SAFETY: whoever uses it follows the rules of `work`.
unsafe impl Send for Loan {}

#[derive(Default)]
struct Round {
    number: u64,
    process: Option<Loan>,
    /// Workers that are not done.
    working: usize,
    failed: bool,
    quit: bool,
}

#[derive(Default)]
struct Shared {
    round: Mutex<Round>,
    start: Condvar,
    done: Condvar,
    /// Whoever has this may use the process.
    kernel: Mutex<()>,
}

impl Shared {
    fn round(&self) -> MutexGuard<'_, Round> {
        self.round.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The workers besides the thread that calls `run`.
pub(crate) struct Workers {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    /// Wakes each worker, the first one included.
    pub alarms: Vec<Arc<Alarm>>,
    /// Which ones have nothing to do.
    idle: u32,
}

impl Workers {
    pub fn new() -> Workers {
        let mut workers = Workers {
            shared: Arc::default(),
            threads: Vec::new(),
            alarms: (0..CORES).map(|_| Arc::new(Alarm::new())).collect(),
            idle: 0,
        };
        workers.start(room());
        workers
    }

    pub fn count(&self) -> usize {
        self.threads.len() + 1
    }

    fn start(&mut self, count: usize) {
        for i in 1..count {
            let shared = self.shared.clone();
            let run = move || wait_for_rounds(&shared, i);
            match std::thread::Builder::new().name(format!("core {i}")).spawn(run) {
                Ok(thread) => self.threads.push(thread),
                Err(_) => return,
            }
        }
    }

    fn stop(&mut self) {
        self.shared.round().quit = true;
        self.shared.start.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.stop();
    }
}

fn wait_for_rounds(shared: &Shared, index: usize) {
    let mut last = 0;
    loop {
        let mut round = shared.round();
        while !round.quit && round.number == last {
            round = shared.start.wait(round).unwrap_or_else(PoisonError::into_inner);
        }
        if round.quit {
            return;
        }
        last = round.number;
        let loan = round.process;
        drop(round);
        if let Some(loan) = loan {
            // Someone else has to notice if this breaks, instead of waiting for ever.
            let result = catch_unwind(AssertUnwindSafe(|| work(loan, index, &shared.kernel)));
            let mut round = shared.round();
            round.failed |= result.is_err();
            round.working -= 1;
            if round.working == 0 {
                shared.done.notify_all();
            }
        }
    }
}

/// Runs the threads of some cores until the time is over or the process ends.
///
/// The process is only touched with the lock held. Without it, a worker only has the registers of the thread that it runs,
/// which nobody else touches as long as the thread is marked as running, its own engine, and the memory, which is made for
/// several threads.
fn work(loan: Loan, me: usize, kernel: &Mutex<()>) {
    renegadelog::threads::set(renegadelog::threads::Role::Core(me));
    let lock = || kernel.lock().unwrap_or_else(PoisonError::into_inner);
    let mut guard = lock();
    // SAFETY: the lock is held, and the owner of the process waits for this function.
    let (mem, alarm, give_up) = unsafe {
        let p = &mut *loan.0;
        (p.mem.clone(), p.workers.alarms[me].clone(), p.give_up)
    };
    let mut looked = cycles().wrapping_sub(LOOK_AGAIN + 1);
    let mut last = None;
    loop {
        // SAFETY: the lock is held, and this ends before it is let go.
        let p = unsafe { &mut *loan.0 };
        if p.end.is_some() || p.recess {
            break;
        }
        // Asking the host for the time takes longer than many of the slices.
        let cycles = cycles();
        if cycles.wrapping_sub(looked) > LOOK_AGAIN {
            looked = cycles;
            let now = Instant::now();
            if now >= give_up {
                break;
            }
            p.look_around(now);
            if me == 0 {
                p.visit(now);
                if p.recess {
                    break;
                }
            }
        }
        if p.system.nv.gpu.has_news() {
            p.hear_from_gpu();
        }
        let Some(next) = p.next_thread(me) else {
            looked = cycles.wrapping_sub(LOOK_AGAIN + 1);
            p.wake_workers(me);
            let (until, exact) = p.next_deadline(me);
            p.workers.idle |= 1 << me;
            if until.is_none() && p.is_stuck() {
                p.end = Some(End::Deadlock);
                break;
            }
            drop(guard);
            idle::wait_until(until.unwrap_or(give_up).min(give_up), exact, &alarm);
            alarm.reset();
            guard = lock();
            // SAFETY: as above.
            unsafe { (*loan.0).workers.idle &= !(1 << me) };
            continue;
        };
        let thread = &mut p.threads[next];
        if last != Some(next) {
            thread.cpu.exclusive = Default::default();
            last = Some(next);
        }
        thread.running = true;
        let cpu: *mut Cpu = &mut *thread.cpu;
        let engine: *mut Engine = &mut *p.engines[me];
        p.wake_workers(me);
        drop(guard);
        // SAFETY: both are in boxes of their own, and nobody else uses them while the thread is marked as running.
        let stop = unsafe { (*engine).run(&mut *cpu, &mem) };
        guard = lock();
        // SAFETY: as above.
        let p = unsafe { &mut *loan.0 };
        p.threads[next].running = false;
        if p.end.is_some() {
            break;
        }
        p.current = next;
        p.handle(stop);
        if let Some(errand) = p.errand.take() {
            p.threads[next].running = true;
            p.wake_workers(me);
            if me == 0 {
                // Someone else has to look at the clock for as long as this takes.
                let idle = p.workers.idle;
                (idle != 0).then(|| p.workers.alarms[idle.trailing_zeros() as usize].ring());
            }
            drop(guard);
            errand();
            guard = lock();
            // SAFETY: as above.
            unsafe { (&mut (*loan.0).threads)[next].running = false };
        }
    }
    // SAFETY: as above. The others may sleep for as long as nothing happens.
    unsafe { (*loan.0).workers.alarms.iter().for_each(|a| a.ring()) };
    drop(guard);
}

impl Process {
    /// Everybody's engine runs the same compiled code.
    pub(crate) fn make_engines(&mut self) {
        while self.engines.len() < self.workers.count() {
            let another = self.engines[0].another();
            self.engines.push(Box::new(another));
        }
    }

    pub(crate) fn work_until(&mut self, give_up: Instant) {
        (self.give_up, self.recess) = (give_up, false);
        self.workers.idle = 0;
        self.workers.alarms.iter().for_each(|a| {
            a.reset();
        });
        let shared = self.workers.shared.clone();
        let others = self.workers.threads.len();
        let loan = Loan(self);
        {
            let mut round = shared.round();
            round.number += 1;
            round.process = Some(loan);
            round.working = others;
        }
        shared.start.notify_all();
        let result = catch_unwind(AssertUnwindSafe(|| work(loan, 0, &shared.kernel)));
        let mut round = shared.round();
        while round.working > 0 {
            round = shared.done.wait(round).unwrap_or_else(PoisonError::into_inner);
        }
        round.process = None;
        let failed = round.failed;
        drop(round);
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
        assert!(!failed, "a core of the guest broke down");
    }

    /// What has to be done at some time.
    fn look_around(&mut self, now: Instant) {
        self.refresh_screen(now);
        self.play_sound(now);
        self.expire_waits(now);
    }

    fn hear_from_gpu(&mut self) {
        assert!(!self.system.nv.gpu.is_broken(), "the GPU broke down");
        for event in self.system.nv.finished() {
            self.signal(Some(event));
        }
        self.show_late();
    }

    /// When a worker has to look around again, and whether threads wait for exactly that time.
    fn next_deadline(&self, me: usize) -> (Option<Instant>, bool) {
        let count = self.workers.count() as u32;
        let mine = self.threads.iter().filter(|t| t.core % count == me as u32);
        let thread = mine.filter_map(|t| t.deadline).min();
        // The first one takes care of what belongs to no thread, unless it is busy.
        let is_first = me == 0;
        let does_shared = is_first || self.workers.idle & 1 == 0;
        let shared = [self.next_vsync(), self.next_sound()].into_iter().flatten().min().filter(|_| does_shared);
        let visit = self.visits.as_ref().map(|v| v.next).filter(|_| is_first);
        let first = thread.into_iter().chain(shared).chain(visit).min();
        (first, first.is_some() && thread == first)
    }

    /// Whether nothing can ever happen again.
    fn is_stuck(&self) -> bool {
        let everyone = (1 << self.workers.count()) - 1;
        self.workers.idle == everyone
            // A worker that was just woken for a thread still counts as idle until it gets the lock.
            && self.threads.iter().all(|t| t.deadline.is_none() && !t.running && !t.is_waiting_for_turn())
            && self.next_vsync().or(self.next_sound()).is_none()
            && !self.system.nv.gpu.is_busy()
            // Everything waits for what somebody types.
            && self.question().is_none()
    }

    /// Wakes workers that something can be done by.
    fn wake_workers(&mut self, me: usize) {
        if std::mem::take(&mut self.clock_changed) && self.workers.idle & 1 != 0 {
            self.workers.alarms[0].ring();
        }
        let mut idle = self.workers.idle & !(1 << me);
        if idle == 0 {
            return;
        }
        let count = self.workers.count() as u32;
        for thread in self.threads.iter().filter(|t| t.is_waiting_for_turn()) {
            let own = 1 << (thread.core % count);
            let any = (0..CORES).filter(|c| thread.cores >> c & 1 != 0).fold(0, |all, c| all | 1u32 << (c % count));
            let ring = if idle & own != 0 { own } else { idle & any };
            if ring != 0 {
                let worker = ring.trailing_zeros();
                self.workers.alarms[worker as usize].ring();
                idle &= !(1 << worker);
                if idle == 0 {
                    return;
                }
            }
        }
    }

    /// The most important thread of a core, and the one that waited the longest if there are several.
    fn best_of(&self, core: u32) -> Option<usize> {
        let ready = self.threads.iter().enumerate().filter(|(_, t)| t.core == core && t.is_waiting_for_turn());
        ready.min_by_key(|(_, t)| (t.effective, t.ran)).map(|(i, _)| i)
    }

    /// Goes to the next core of a worker with something to do.
    fn next_thread(&mut self, me: usize) -> Option<usize> {
        let count = self.workers.count() as u32;
        let last = self.core[me];
        for i in 1..=CORES {
            let core = (last + i) % CORES;
            if core % count != me as u32 {
                continue;
            }
            let next = self.best_of(core).or_else(|| {
                // An idle core takes a thread that does not get its turn on its own.
                let can_move = |t: &crate::Thread| t.is_waiting_for_turn() && t.core != core && t.cores >> core & 1 != 0;
                let is_busy = |core| self.threads.iter().any(|t| t.running && t.core == core);
                let mut waiting = (0..self.threads.len()).filter(|&i| can_move(&self.threads[i]));
                waiting.find(|&i| {
                    let own = self.threads[i].core;
                    is_busy(own) || self.best_of(own) != Some(i)
                })
            });
            if let Some(next) = next {
                self.core[me] = core;
                self.turns += 1;
                let thread = &mut self.threads[next];
                (thread.core, thread.ran) = (core, self.turns);
                return Some(next);
            }
        }
        None
    }
}

impl crate::Thread {
    fn is_waiting_for_turn(&self) -> bool {
        self.state == State::Ready && !self.paused && !self.running
    }
}
