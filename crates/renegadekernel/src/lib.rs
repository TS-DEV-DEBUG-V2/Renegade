// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/lib.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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

//! High-level emulation of the Horizon kernel: one process, its threads and its supervisor calls.
//!
//! Guest threads take turns on one host thread. They run round robin whatever their priority, because threads of
//! different priorities run side by side on a real console's cores and may wait for each other. Priority still
//! decides who gets a lock first.

mod calls;
mod idle;
mod ipc;
mod services;
mod svc;
mod sync;

pub use services::audio::{Speaker, RATE as SOUND_RATE};
pub use services::display::{Frame, Shown};
pub use services::hid::{button, Controller, Touch, MAX_TOUCHES, SCREEN};
pub use services::keyboard::{Kind as KeyboardKind, Question};
pub use services::motion::Motion;
pub use services::net::Access as NetworkAccess;
pub use services::vibration::Vibration;
pub use services::users::{User, FIRST as FIRST_USER, MOST as MOST_USERS};

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use renegadecpu::mem::{self, Memory, Perm, Shared};
use renegadecpu::{interp, Cpu, Stop, SP};
use renegadeloader::data::Data;
use renegadeloader::{Module, Npdm};

/// Instructions a thread runs before the next one gets its turn.
const QUANTUM: u64 = 100_000;
const CORES: u32 = 4;
/// Cycles after which the kernel looks at the clock again, some tens of microseconds.
const LOOK_AGAIN: u64 = 100_000;

/// A counter that is quick to read and goes up with time.
fn cycles() -> u64 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: every x86-64 processor has it.
    return unsafe { std::arch::x86_64::_rdtsc() };
    #[cfg(not(target_arch = "x86_64"))]
    {
        // Always look at the clock.
        use std::sync::atomic::{AtomicU64, Ordering};
        static CALLS: AtomicU64 = AtomicU64::new(0);
        CALLS.fetch_add(LOOK_AGAIN + 1, Ordering::Relaxed)
    }
}
const PAGE: u64 = mem::PAGE_SIZE;

const CODE_BASE: u64 = 0x71_0000_0000;
const TLS_BASE: u64 = 0x38_0000_0000;
const MAIN_STACK_TOP: u64 = 0x39_0000_0000;
/// Address and size of the texts in which homebrew names the program to run after it.
const NEXT_PATH: (u64, usize) = (MAIN_STACK_TOP + PAGE, 0x200);
const NEXT_ARGUMENTS: (u64, usize) = (NEXT_PATH.0 + 0x200, 0x800);
/// Where homebrew returns to. Nothing is mapped there.
const RETURN_ADDRESS: u64 = 0x7f_ffff_f000;
const ALIAS_REGION: (u64, u64) = (0x10_0000_0000, 0x10_0000_0000);
const HEAP_REGION: (u64, u64) = (0x20_0000_0000, 0x1_8000_0000);
const STACK_REGION: (u64, u64) = (0x30_0000_0000, 0x8000_0000);
/// What a retail console gives an application.
const TOTAL_MEMORY: u64 = 0xcd50_0000;

/// Horizon memory states, as `QueryMemory` reports them.
mod state {
    pub const CODE: u32 = 3;
    pub const CODE_DATA: u32 = 4;
    pub const HEAP: u32 = 5;
    pub const STACK: u32 = 0xb;
    pub const THREAD_LOCAL: u32 = 0xc;
    pub const ALIAS: u32 = 5;
    pub const SHARED: u32 = 6;
    pub const OUTSIDE: u32 = 0x10;
}

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// The 19.2 MHz system counter.
fn ticks() -> u64 {
    (start().elapsed().as_nanos() * 192 / 10_000) as u64
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EngineKind {
    /// The JIT where there is one, otherwise the interpreter.
    Best,
    Interpreter,
}

enum Engine {
    #[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
    Jit(Box<renegadecpu::jit::Jit>),
    Interpreter,
}

impl Engine {
    fn new(kind: EngineKind) -> std::io::Result<Engine> {
        #[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
        if kind == EngineKind::Best {
            return Ok(Engine::Jit(Box::new(renegadecpu::jit::Jit::new()?)));
        }
        let _ = kind;
        Ok(Engine::Interpreter)
    }

    fn run(&mut self, cpu: &mut Cpu, mem: &mut Memory) -> Option<Stop> {
        match self {
            #[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
            Engine::Jit(jit) => jit.run(cpu, mem, QUANTUM),
            Engine::Interpreter => interp::run(cpu, mem, QUANTUM),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Object {
    Thread(usize),
    /// Both ends of an event.
    Event(usize),
    Session(usize),
    Shared(usize),
    /// How much of everything the process may have.
    Limits,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum State {
    Created,
    Ready,
    Sleeping,
    /// Until it is time to repeat a call to a service that could not be answered yet.
    CallingAgain,
    WaitingObjects(Vec<Object>),
    /// `mutex` is the address of the lock word, `tag` the handle to store there, and `owner` the thread that has it.
    WaitingLock { mutex: u64, tag: u32, owner: usize },
    WaitingCondition { mutex: u64, condition: u64, tag: u32 },
    WaitingAddress(u64),
    Dead,
}

struct Thread {
    cpu: Cpu,
    state: State,
    /// When a timed wait gives up.
    deadline: Option<Instant>,
    /// Somebody wants its next wait for objects to end at once.
    cancelled: bool,
    /// Low numbers go first.
    priority: u32,
    /// The same, or that of a more important thread that waits for a lock of this one.
    effective: u32,
    core: u32,
    /// The cores that it may move to.
    cores: u64,
    /// Another thread stopped it for a while.
    paused: bool,
    /// When it last ran, counted in turns.
    ran: u64,
}

/// Why the process is no longer running.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum End {
    Exited,
    /// Every thread waits and nothing can wake them.
    Deadlock,
    /// The guest called `Break`.
    Aborted { reason: u64, pc: u64 },
    Crashed { stop: Stop, pc: u64, lr: u64 },
    /// A supervisor call that Renegade does not have yet.
    MissingCall { number: u16, pc: u64 },
    TimedOut,
}

pub struct Process {
    pub mem: Memory,
    /// Everything the guest printed with `OutputDebugString`.
    pub output: Vec<u8>,
    engine: Engine,
    threads: Vec<Thread>,
    /// The running thread.
    current: usize,
    /// The core whose turn it is, and how many turns there have been.
    core: u32,
    turns: u64,
    /// Where threads run that do not say.
    default_core: u32,
    handles: HashMap<u32, Object>,
    next_handle: u32,
    events: Vec<bool>,
    sessions: Vec<Option<ipc::Session>>,
    shared: Vec<Shared>,
    system: services::System,
    /// Set by services that cannot answer yet.
    retry: bool,
    /// Service commands already reported as missing.
    reported: HashSet<(String, u32)>,
    /// Service commands and their results that are already in the log.
    told: HashSet<(&'static str, u32, u32)>,
    heap_size: u64,
    /// Memory that the program placed itself, and what it asked for to do so.
    placed: u64,
    system_resource: u64,
    program_id: u64,
    /// Address and size of every loaded module.
    modules: Vec<(u64, u64)>,
    end: Option<End>,
}

impl Drop for Process {
    fn drop(&mut self) {
        #[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
        if let Engine::Jit(jit) = &mut self.engine {
            jit.save(&self.mem);
        }
    }
}

impl Process {
    /// Keeps compiled code in this folder, which should be for one program only.
    pub fn set_code_cache(&mut self, folder: PathBuf) {
        #[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
        if let Engine::Jit(jit) = &mut self.engine {
            jit.set_cache(folder);
        }
        #[cfg(not(all(target_arch = "x86_64", any(windows, target_os = "linux"))))]
        let _ = folder;
    }

    /// Gives the 3D engine something that draws for it.
    pub fn set_renderer(&mut self, renderer: Box<dyn renegademaxwell::render::Renderer>) {
        self.system.nv.renderer = Some(renderer);
    }

    /// Where sound goes.
    pub fn set_speaker(&mut self, speaker: Speaker) {
        self.system.audio.speaker = Some(speaker);
    }

    /// A homebrew program. It sees the folder `sd` as its SD card. `arguments` is its command line,
    /// which starts with its own path, like `sdmc:/switch/game.nro`.
    pub fn homebrew(module: &Module, sd: PathBuf, arguments: &str, engine: EngineKind) -> std::io::Result<Process> {
        let mut p = Process::new(engine)?;
        p.system.sd = Some(sd);
        let entry = p.load_module(module);
        let main = p.main_thread(entry, 0x10_0000, 44, 0);
        // The homebrew ABI passes a list of (key, flags, two values).
        const MAIN_THREAD: u32 = 1;
        const NEXT_PROGRAM: u32 = 2;
        const ARGUMENTS: u32 = 5;
        const APPLET_TYPE: u32 = 7;
        const HORIZON_VERSION: u32 = 16;
        const APPLICATION: u64 = 0;
        /// Where the arguments go in the config page.
        const ARGUMENTS_AT: u64 = 0x800;
        let at = MAIN_STACK_TOP;
        let [major, minor, micro] = services::FIRMWARE.map(u64::from);
        let mut config = Vec::new();
        for (key, first, second) in [
            (MAIN_THREAD, main as u64, 0),
            (NEXT_PROGRAM, NEXT_PATH.0, NEXT_ARGUMENTS.0),
            (ARGUMENTS, 0, at + ARGUMENTS_AT),
            (APPLET_TYPE, APPLICATION, 0),
            (HORIZON_VERSION, major << 16 | minor << 8 | micro, 0),
            (0, 0, 0),
        ] {
            config.extend_from_slice(&(key as u64).to_le_bytes());
            config.extend_from_slice(&first.to_le_bytes());
            config.extend_from_slice(&second.to_le_bytes());
        }
        // The page is zero, which ends the text.
        let arguments = arguments.as_bytes();
        let arguments = &arguments[..arguments.len().min((PAGE - ARGUMENTS_AT) as usize - 1)];
        p.mem.map(at, 2 * PAGE, Perm::RW, state::CODE_DATA).expect("the config page is free");
        p.mem.write_bytes(at, &config).expect("just mapped");
        p.mem.write_bytes(at + ARGUMENTS_AT, arguments).expect("just mapped");
        let cpu = &mut p.threads[0].cpu;
        cpu.x[0] = at;
        cpu.x[1] = u64::MAX;
        cpu.x[30] = RETURN_ADDRESS;
        Ok(p)
    }

    /// A retail title. `modules` are in load order, starting with `rtld`.
    pub fn application(modules: &[Module], npdm: &Npdm, engine: EngineKind) -> std::io::Result<Process> {
        let mut p = Process::new(engine)?;
        p.program_id = npdm.program_id;
        p.default_core = npdm.core as u32 % CORES;
        p.system_resource = npdm.system_resource as u64;
        let entries: Vec<u64> = modules.iter().map(|m| p.load_module(m)).collect();
        let entry = entries.first().copied().unwrap_or(CODE_BASE);
        let stack = (npdm.stack_size as u64).max(PAGE).next_multiple_of(PAGE);
        let main = p.main_thread(entry, stack, npdm.priority as u32, npdm.core as u32);
        p.threads[0].cpu.x[1] = main as u64;
        Ok(p)
    }

    fn new(engine: EngineKind) -> std::io::Result<Process> {
        Ok(Process {
            mem: Memory::new(),
            output: Vec::new(),
            engine: Engine::new(engine)?,
            threads: Vec::new(),
            current: 0,
            core: 0,
            turns: 0,
            default_core: 0,
            handles: HashMap::new(),
            next_handle: 0x8001,
            events: Vec::new(),
            sessions: Vec::new(),
            shared: Vec::new(),
            system: services::System::default(),
            retry: false,
            reported: HashSet::new(),
            told: HashSet::new(),
            heap_size: 0,
            placed: 0,
            system_resource: 0,
            program_id: 0,
            modules: Vec::new(),
            end: None,
        })
    }

    fn load_module(&mut self, module: &Module) -> u64 {
        let base = self.modules.last().map_or(CODE_BASE, |&(at, size)| at + size);
        let size = (module.image.len() as u64).max(PAGE);
        self.mem.map(base, size, Perm::RW, state::CODE_DATA).expect("module space is free");
        self.mem.write_bytes(base, &module.image).expect("just mapped");
        for (segment, perm) in [(module.text, Perm::RX), (module.rodata, Perm::R)] {
            if segment.size != 0 {
                let at = base + segment.offset as u64;
                self.mem.protect(at, segment.size as u64, perm).expect("segments lie inside the image");
                self.mem.set_state(at, segment.size as u64, state::CODE).expect("segments lie inside the image");
            }
        }
        let id: String = module.build_id[..8].iter().map(|b| format!("{b:02x}")).collect();
        renegadelog::info!(Loader, "Module {} at {base:#x}, {} KB, build {id}", self.modules.len(), size >> 10);
        self.modules.push((base, size));
        base
    }

    fn main_thread(&mut self, entry: u64, stack: u64, priority: u32, core: u32) -> u32 {
        self.mem.map(MAIN_STACK_TOP - stack, stack, Perm::RW, state::STACK).expect("stack space is free");
        let handle = self.create_thread(entry, 0, MAIN_STACK_TOP, priority, core);
        self.threads[0].state = State::Ready;
        handle
    }

    fn create_thread(&mut self, entry: u64, arg: u64, stack_top: u64, priority: u32, core: u32) -> u32 {
        let index = self.threads.len();
        let tls = TLS_BASE + index as u64 * PAGE;
        self.mem.map(tls, PAGE, Perm::RW, state::THREAD_LOCAL).expect("thread-local space is free");
        let mut cpu = Cpu::new(ticks);
        cpu.pc = entry;
        cpu.x[0] = arg;
        cpu.x[SP] = stack_top;
        cpu.tpidrro = tls;
        // Negative numbers stand for the usual core.
        let core = if core < CORES { core } else { self.default_core };
        self.threads.push(Thread {
            cpu,
            state: State::Created,
            deadline: None,
            cancelled: false,
            priority,
            effective: priority,
            core,
            cores: 1 << core,
            paused: false,
            ran: 0,
        });
        self.add_handle(Object::Thread(index))
    }

    fn add_handle(&mut self, object: Object) -> u32 {
        let handle = self.next_handle;
        self.next_handle += 1;
        self.handles.insert(handle, object);
        handle
    }

    /// Runs until the process ends or `limit` has passed.
    pub fn run(&mut self, limit: Duration) -> End {
        let give_up = Instant::now() + limit;
        let mut looked = cycles().wrapping_sub(LOOK_AGAIN + 1);
        loop {
            if let Some(end) = &self.end {
                return end.clone();
            }
            // Asking the host for the time takes longer than many of the slices.
            let cycles = cycles();
            if cycles.wrapping_sub(looked) > LOOK_AGAIN {
                looked = cycles;
                let now = Instant::now();
                if now >= give_up {
                    return End::TimedOut;
                }
                self.refresh_screen(now);
                self.play_sound(now);
                self.expire_waits(now);
            }
            let Some(next) = self.next_thread() else {
                looked = cycles.wrapping_sub(LOOK_AGAIN + 1);
                let thread = self.threads.iter().filter_map(|t| t.deadline).min();
                match thread.into_iter().chain(self.next_vsync()).chain(self.next_sound()).min() {
                    Some(deadline) => idle::wait_until(deadline.min(give_up), thread == Some(deadline)),
                    // Everything waits for what somebody types.
                    None if self.question().is_some() => idle::wait_until(give_up, false),
                    None => return End::Deadlock,
                }
                continue;
            };
            if next != self.current {
                self.threads[next].cpu.exclusive = Default::default();
                self.current = next;
            }
            self.run_current();
        }
    }

    /// The most important thread of a core, and the one that waited the longest if there are several.
    fn best_of(&self, core: u32) -> Option<usize> {
        let ready = self.threads.iter().enumerate().filter(|(_, t)| t.state == State::Ready && t.core == core && !t.paused);
        ready.min_by_key(|(_, t)| (t.effective, t.ran)).map(|(i, _)| i)
    }

    /// Goes to the next core with something to do. All cores share one host thread and take turns.
    fn next_thread(&mut self) -> Option<usize> {
        for i in 1..=CORES {
            let core = (self.core + i) % CORES;
            let next = self.best_of(core).or_else(|| {
                // An idle core takes a thread that does not get its turn on its own.
                let ready = |t: &Thread| t.state == State::Ready && !t.paused && t.core != core && t.cores >> core & 1 != 0;
                let mut waiting = (0..self.threads.len()).filter(|&i| ready(&self.threads[i]));
                waiting.find(|&i| self.best_of(self.threads[i].core) != Some(i))
            });
            if let Some(next) = next {
                self.core = core;
                self.turns += 1;
                let thread = &mut self.threads[next];
                (thread.core, thread.ran) = (core, self.turns);
                return Some(next);
            }
        }
        None
    }

    /// The path and command line of the program that homebrew wants to run after it.
    pub fn next_program(&self) -> Option<(String, String)> {
        let read = |(at, size): (u64, usize)| {
            let mut text = vec![0; size];
            self.mem.read_bytes(at, &mut text).ok()?;
            text.truncate(text.iter().position(|&b| b == 0)?);
            String::from_utf8(text).ok()
        };
        Some((read(NEXT_PATH).filter(|p| !p.is_empty())?, read(NEXT_ARGUMENTS)?))
    }

    /// The picture on screen, and how many there have been.
    pub fn frame(&self) -> (&Frame, u64) {
        (&self.system.display.frame, self.system.display.shown)
    }

    /// The data that came with a retail title.
    pub fn set_data(&mut self, data: Data) {
        self.system.data = Some(Arc::new(data));
    }

    /// Who can play. The first one does.
    pub fn set_users(&mut self, users: Vec<User>) {
        self.system.users = services::users::Users::new(users);
    }

    /// The folder in which the program finds what it saved earlier.
    pub fn set_saves(&mut self, folder: PathBuf) {
        self.system.saves = Some(folder);
    }

    /// How much of the network the program can use, which is nothing until this is called.
    pub fn set_network(&mut self, access: NetworkAccess) {
        self.system.net.access = access;
    }

    pub fn set_controller(&mut self, controller: Controller) {
        let pressed = controller.buttons & !self.system.controller.buttons;
        if pressed != 0 {
            renegadelog::debug!(Input, "Pressed {}", services::hid::names(pressed));
        }
        for touch in controller.touches.iter().flatten() {
            if !self.system.controller.touches.iter().flatten().any(|t| t.finger == touch.finger) {
                renegadelog::debug!(Input, "Touched the screen at {}, {}", touch.x, touch.y);
            }
        }
        self.system.controller = controller;
    }

    fn run_current(&mut self) {
        let cpu = &mut self.threads[self.current].cpu;
        match self.engine.run(cpu, &mut self.mem) {
            None => {}
            Some(Stop::Svc(number)) => self.supervisor_call(number),
            Some(Stop::Fault(_)) if cpu.pc == RETURN_ADDRESS => self.end = Some(End::Exited),
            Some(stop) => self.end = Some(End::Crashed { stop, pc: cpu.pc, lr: cpu.x[30] }),
        }
    }

    /// What every thread does now.
    pub fn threads(&self) -> Vec<String> {
        let line = |(i, t): (usize, &Thread)| format!("Thread {i}: {:x?} at {}", t.state, self.locate(t.cpu.pc));
        self.threads.iter().enumerate().map(line).collect()
    }

    /// What the running thread was doing, for when the program did not end well.
    pub fn report(&self) -> Vec<String> {
        const MOST_CALLS: usize = 24;
        let thread = &self.threads[self.current];
        let cpu = &thread.cpu;
        let mut lines = vec![format!("Thread {} of {}, SP {:#x}", self.current, self.threads.len(), cpu.x[SP as usize])];
        for (i, values) in cpu.x[..31].chunks(4).enumerate() {
            let values = values.iter().enumerate().map(|(j, v)| format!("{:<4}{v:016x}", format!("X{}", i * 4 + j)));
            lines.push(values.collect::<Vec<_>>().join("  "));
        }
        lines.push(format!("at   {}", self.locate(cpu.pc)));
        lines.push(format!("from {}", self.locate(cpu.x[30])));
        // Functions keep a list of their callers on the stack.
        let mut frame = cpu.x[29];
        for _ in 0..MOST_CALLS {
            let mut entry = [0; 16];
            if frame % 8 != 0 || self.mem.read_bytes(frame, &mut entry).is_err() {
                break;
            }
            let [next, caller] = [0, 8].map(|at| u64::from_le_bytes(entry[at..at + 8].try_into().unwrap()));
            if caller == 0 {
                break;
            }
            lines.push(format!("from {}", self.locate(caller)));
            // Callers are always further up.
            if next <= frame {
                break;
            }
            frame = next;
        }
        lines
    }

    /// Names a code address by module, for messages.
    pub fn locate(&self, address: u64) -> String {
        match self.modules.iter().position(|&(at, size)| (at..at + size).contains(&address)) {
            Some(i) => format!("module {i} + {:#x}", address - self.modules[i].0),
            None => format!("{address:#x}"),
        }
    }
}
