// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/states.rs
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

//! Going back to an earlier moment of a program: its memory, its threads, and what the console knew about it.
//!
//! Services are not copied but shared with the state, so one is only good until the program ends. Apart from the GPU, the
//! display and sound they keep little that matters: programs say themselves where in a file they read. What is on the disk, such as saves, stays as it is.

use std::collections::HashMap;
use std::time::Instant;

use renegadecpu::mem::{snapshot::Snapshot, Shared};

use crate::services::{audio, display, nv};
use crate::{ipc, speed, Object, Process, Thread};

pub struct State {
    memory: Snapshot,
    /// When it was made, by both clocks.
    made: Instant,
    time: u64,
    threads: Vec<Thread>,
    handles: HashMap<u32, Object>,
    next_handle: u32,
    events: Vec<bool>,
    sessions: Vec<Option<ipc::Session>>,
    shared: Vec<Shared>,
    heap_size: u64,
    placed: u64,
    hid: Option<usize>,
    user_told: bool,
    is_docked: bool,
    nv: nv::kept::Kept,
    display: display::kept::Kept,
    audio: audio::kept::Kept,
}

impl State {
    /// How much memory it takes.
    pub fn size(&self) -> u64 {
        self.memory.size()
    }
}

/// Why there is no state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoState {
    /// The program ended, or never started.
    Ended,
    /// The GPU does not get done.
    Busy,
    /// Somebody types or chooses something, and that window does not come back.
    Typing,
}

impl Process {
    /// Lets the GPU finish and tells threads about it, so that nothing is on its way.
    fn come_to_rest(&mut self) -> Result<(), NoState> {
        if self.end.is_some() {
            return Err(NoState::Ended);
        }
        if self.question().is_some() || self.screen().is_some() {
            return Err(NoState::Typing);
        }
        if !self.system.nv.wait_for_gpu() {
            return Err(NoState::Busy);
        }
        for event in self.system.nv.finished() {
            self.signal(Some(event));
        }
        Ok(())
    }

    /// Only between two calls of `run`, like the next one.
    pub fn save_state(&mut self) -> Result<State, NoState> {
        self.come_to_rest()?;
        let began = Instant::now();
        let nv = self.system.nv.keep();
        let state = State {
            memory: self.mem.snapshot(),
            made: Instant::now(),
            time: speed::time(),
            threads: self.threads.clone(),
            handles: self.handles.clone(),
            next_handle: self.next_handle,
            events: self.events.clone(),
            sessions: self.sessions.clone(),
            shared: self.shared.clone(),
            heap_size: self.heap_size,
            placed: self.placed,
            hid: self.system.hid,
            user_told: self.system.user_told,
            is_docked: self.system.dock.is_docked,
            nv,
            display: self.system.display.keep(),
            audio: self.system.audio.keep(),
        };
        renegadelog::info!(Kernel, "Saved a state of {} MB in {} ms", state.size() >> 20, began.elapsed().as_millis());
        Ok(state)
    }

    /// Goes back to a state of this program. It can be used any number of times.
    pub fn load_state(&mut self, state: &State) -> Result<(), NoState> {
        self.come_to_rest()?;
        let began = Instant::now();
        let changed = self.mem.go_back(&state.memory);
        self.system.nv.go_back(&state.nv);
        let gpu = &mut self.system.nv.gpu;
        self.system.display.go_back(&state.display, || gpu.lost_picture());
        self.system.audio.go_back(&state.audio);
        self.threads = state.threads.clone();
        // Those that wait go on waiting for as long as they still had to.
        let passed = state.made.elapsed();
        for thread in &mut self.threads {
            thread.deadline = thread.deadline.map(|at| at + passed);
        }
        speed::set_time(state.time);
        self.handles = state.handles.clone();
        self.events = state.events.clone();
        self.sessions = state.sessions.clone();
        self.shared = state.shared.clone();
        (self.next_handle, self.heap_size, self.placed) = (state.next_handle, state.heap_size, state.placed);
        (self.system.hid, self.system.user_told) = (state.hid, state.user_told);
        self.system.dock.is_docked = state.is_docked;
        self.system.npads.forget();
        (self.current, self.retry, self.clock_changed) = (0, false, true);
        renegadelog::info!(Kernel, "Loaded a state in {} ms, with {} MB that changed", began.elapsed().as_millis(), changed >> 8);
        Ok(())
    }
}
