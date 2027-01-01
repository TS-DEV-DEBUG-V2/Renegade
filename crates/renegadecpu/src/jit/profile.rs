// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadecpu/src/jit/profile.rs
//   Part of: renegadecpu - the ARM64 processor: memory, interpreter and the JIT for x86-64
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

//! Counts the instructions that compiled code hands to the interpreter, to find what needs a fast path.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub static BLOCKS: AtomicU64 = AtomicU64::new(0);

/// Nanoseconds in guest code, instructions run there, and time slices.
pub static GUEST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Sampled interpreter calls and their nanoseconds.
pub static SAMPLED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub fn add(counter: &AtomicU64, n: u64) {
    counter.fetch_add(n, Ordering::Relaxed);
}

thread_local! {
    static COUNTS: RefCell<HashMap<u32, (u64, u32)>> = RefCell::default();
}

struct Hot {
    pc: u64,
    words: Vec<u32>,
    runs: *const u64,
}

thread_local! {
    static HOT: RefCell<Vec<Hot>> = RefCell::default();
}

/// Address of a new counter that the block adds to whenever it runs.
pub(super) fn counter(pc: u64, words: &[u32]) -> u64 {
    // Code may use the counter for as long as the program runs.
    let runs: *const u64 = Box::leak(Box::new(0));
    HOT.with_borrow_mut(|h| h.push(Hot { pc, words: words.to_vec(), runs }));
    runs as u64
}

/// Prints the blocks that most instructions were in.
fn print_hot() {
    HOT.with_borrow(|hot| {
        // SAFETY: counters are never freed, and no compiled code runs now.
        let mut all: Vec<_> = hot.iter().map(|h| (unsafe { h.runs.read_volatile() } * h.words.len() as u64, h)).collect();
        all.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        let total: u64 = all.iter().map(|a| a.0).sum();
        for (count, h) in all.into_iter().take(14) {
            println!("{:5.1}% of instructions in the block at {:x}, run {} times", count as f64 * 100.0 / total as f64, h.pc, count / h.words.len() as u64);
            for &w in &h.words {
                println!("    {w:08x}  {:?}", crate::decode::decode(w));
            }
        }
    });
}

/// The word without registers, so that the same operations count together.
fn operation(word: u32) -> u32 {
    let vector_or_float = word >> 25 & 7 == 7;
    word & if vector_or_float { 0xffe0_fc00 } else { 0xffc0_0c00 }
}

/// Counts an instruction, and times one in 64.
pub(super) struct Timer(Option<Instant>);

impl Timer {
    pub(super) fn new(word: u32) -> Timer {
        let n = count(word);
        Timer((n % 64 == 0).then(Instant::now))
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(start) = self.0 {
            add(&SAMPLED[0], 1);
            add(&SAMPLED[1], start.elapsed().as_nanos() as u64);
        }
    }
}

/// What all threads have counted so far, a few less than there were.
static ALL: Mutex<BTreeMap<u32, (u64, u32)>> = Mutex::new(BTreeMap::new());

fn count(word: u32) -> u64 {
    const TOGETHER: u64 = 1024;
    COUNTS.with_borrow_mut(|c| {
        let entry = c.entry(operation(word)).or_insert((0, word));
        entry.0 += 1;
        if entry.0 % TOGETHER == 0 {
            ALL.lock().unwrap().entry(operation(word)).or_insert((0, word)).0 += TOGETHER;
        }
        entry.0
    })
}

pub fn print(time: Duration) {
    print_hot();
    {
        let c = ALL.lock().unwrap();
        let mut all: Vec<_> = c.values().copied().collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        let total: u64 = all.iter().map(|a| a.0).sum();
        let per_second = total as f64 / time.as_secs_f64() / 1e6;
        println!("{} blocks compiled, {per_second:.1} M interpreted/s", BLOCKS.load(Ordering::Relaxed));
        let [ns, instructions, slices] = [0, 1, 2].map(|i| GUEST[i].load(Ordering::Relaxed) as f64);
        println!("guest code: {:.0}% of the time, {:.1} M instructions/s in it, {slices} slices",
            ns / time.as_nanos() as f64 * 100.0, instructions / ns * 1e3);
        let [n, ns] = [0, 1].map(|i| SAMPLED[i].load(Ordering::Relaxed) as f64);
        println!("an interpreted instruction takes {:.0} ns with timing, {:.0}% of the time", ns / n, ns / n * total as f64 / time.as_nanos() as f64 * 100.0);
        for (count, word) in all.into_iter().take(45) {
            println!("{:5.1}%  {word:08x}", count as f64 * 100.0 / total as f64);
        }
    }
}

/// Looks at where all threads of this program are, some hundred times a second.
#[cfg(windows)]
pub mod sampler {
    use std::ffi::c_void;
    use std::sync::Mutex;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentProcess() -> *mut c_void;
        fn CreateToolhelp32Snapshot(what: u32, process: u32) -> *mut c_void;
        fn Thread32First(snapshot: *mut c_void, entry: *mut [u32; 7]) -> i32;
        fn Thread32Next(snapshot: *mut c_void, entry: *mut [u32; 7]) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn OpenThread(access: u32, inherit: i32, id: u32) -> *mut c_void;
        fn SuspendThread(thread: *mut c_void) -> u32;
        fn ResumeThread(thread: *mut c_void) -> u32;
        fn GetThreadContext(thread: *mut c_void, context: *mut Context) -> i32;
        fn ReadProcessMemory(process: *mut c_void, from: u64, to: *mut c_void, size: usize, read: *mut usize) -> i32;
    }

    #[repr(C, align(16))]
    struct Context([u8; 1232]);

    /// Addresses, those of the first callers inside this program, and the thread.
    static SAMPLES: Mutex<Vec<[u64; 12]>> = Mutex::new(Vec::new());

    /// Threads by their handles and numbers, without this one.
    fn threads() -> Vec<(usize, u32)> {
        const THREADS: u32 = 4;
        const SUSPEND_AND_READ: u32 = 0x0002 | 0x0008;
        let mut all = Vec::new();
        // SAFETY: the entry has the size that it says.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(THREADS, 0);
            let mut entry = [28u32, 0, 0, 0, 0, 0, 0];
            let mut more = Thread32First(snapshot, &mut entry);
            while more != 0 {
                if entry[3] == GetCurrentProcessId() && entry[2] != GetCurrentThreadId() {
                    all.push((OpenThread(SUSPEND_AND_READ, 0, entry[2]) as usize, entry[2]));
                }
                more = Thread32Next(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
        all
    }

    /// Starts looking after some seconds, once.
    pub fn start() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let Some(after) = std::env::var("RENEGADE_SAMPLES_AFTER").ok().and_then(|v| v.parse().ok()) else { return };
        ONCE.call_once(|| {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(after));
                let all = threads();
                loop {
                    all.iter().for_each(|&(thread, id)| look(thread, id));
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            });
        });
    }

    fn look(thread: usize, id: u32) {
        const CONTROL: u32 = 0x0010_0001;
        let mut context = Context([0; 1232]);
        context.0[0x30..0x34].copy_from_slice(&CONTROL.to_le_bytes());
        let mut stack = [0u64; 400];
        // SAFETY: the thread is only stopped for reading its registers, and nothing is locked or allocated meanwhile.
        let read = unsafe {
            SuspendThread(thread as *mut c_void);
            let read = GetThreadContext(thread as *mut c_void, &mut context);
            let rsp = u64::from_le_bytes(context.0[0x98..0xa0].try_into().unwrap());
            if read != 0 {
                // The stack may end sooner.
                for (i, piece) in stack.chunks_mut(50).enumerate() {
                    let from = rsp + i as u64 * 400;
                    ReadProcessMemory(GetCurrentProcess(), from, piece.as_mut_ptr() as *mut c_void, 400, std::ptr::null_mut());
                }
            }
            ResumeThread(thread as *mut c_void);
            read
        };
        if read != 0 {
            let own = start as *const () as u64 >> 26;
            let mut sample = [0; 12];
            sample[0] = u64::from_le_bytes(context.0[0xf8..0x100].try_into().unwrap());
            let callers = stack.into_iter().filter(|a| a >> 26 == own);
            sample[1..11].iter_mut().zip(callers).for_each(|(s, a)| *s = a);
            sample[11] = id as u64;
            SAMPLES.lock().unwrap().push(sample);
        }
    }

    /// Writes the samples and the compiled code into `folder`.
    pub fn save<'a>(folder: &str, base: u64, code: &[u8], blocks: impl Iterator<Item = (&'a u64, &'a u64)>) {
        let samples = SAMPLES.lock().unwrap();
        let mut text = format!("base {base:x} {:x} {:x}\n", code.len(), start as *const () as u64);
        for (pc, at) in blocks {
            text += &format!("block {pc:x} {at:x}\n");
        }
        for sample in samples.iter() {
            text += &format!("{sample:x?}\n");
        }
        let _ = std::fs::write(format!("{folder}/samples.txt"), text);
        let _ = std::fs::write(format!("{folder}/code.bin"), code);
    }
}
