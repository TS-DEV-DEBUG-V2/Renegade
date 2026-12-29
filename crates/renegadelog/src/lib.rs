// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadelog/src/lib.rs
//   Part of: renegadelog - the colorful log in the terminal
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

//! What the emulator tells about itself in the terminal: one line for each thing that happens, with a time, how
//! important it is, and the part that it comes from.

use std::collections::{HashSet, VecDeque};
use std::fmt::{Arguments, Write as _};
use std::fs::File;
use std::io::{self, IsTerminal, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// From the most important to the least.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum Level {
    Error,
    Warning,
    Info,
    Debug,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    App,
    Loader,
    Kernel,
    Service,
    Files,
    Gpu,
    Shader,
    Display,
    Sound,
    Input,
    Network,
    Speed,
    /// What the program itself writes.
    Guest,
}

pub type Color = (u8, u8, u8);

const DIM: Color = (120, 120, 130);
const TEXT: Color = (215, 215, 220);
const VALUE: Color = (255, 205, 110);

static LEVEL: AtomicU8 = AtomicU8::new(Level::Warning as u8);
static COLORS: AtomicBool = AtomicBool::new(false);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static SEEN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);
static STORY: Mutex<Story> = Mutex::new(Story { file: None, recent: VecDeque::new(), last: None, repeats: 0 });

/// How many lines are kept for whoever wants to show them.
const RECENT: usize = 300;

/// A line that was told.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub time: Duration,
    pub level: Level,
    pub part: Part,
    pub message: String,
}

struct Story {
    file: Option<File>,
    recent: VecDeque<Entry>,
    last: Option<(Level, Part, String)>,
    /// How often the last line came again without being told.
    repeats: u64,
}

/// What has happened so far, for showing how busy the emulator is.
pub mod counts {
    use std::sync::atomic::{AtomicU64, Ordering};

    pub struct Count(AtomicU64);

    impl Count {
        pub fn add(&self, n: u64) {
            self.0.fetch_add(n, Ordering::Relaxed);
        }

        pub fn get(&self) -> u64 {
            self.0.load(Ordering::Relaxed)
        }
    }

    pub static DRAWS: Count = Count(AtomicU64::new(0));
    pub static SHADERS: Count = Count(AtomicU64::new(0));
    pub static PIPELINES: Count = Count(AtomicU64::new(0));
    pub static TEXTURES: Count = Count(AtomicU64::new(0));
    /// Requests to services.
    pub static REQUESTS: Count = Count(AtomicU64::new(0));
}

/// Has to be called for more than warnings to show. Before that, as in tests, nothing is colored either.
pub fn start(level: Level) {
    LazyLock::force(&START);
    LEVEL.store(level as u8, Ordering::Relaxed);
    let wanted = match std::env::var_os("CLICOLOR_FORCE") {
        Some(force) if force != "0" => true,
        _ => std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal() && host::enable_colors(),
    };
    COLORS.store(wanted, Ordering::Relaxed);
}

/// Changes how much is told.
pub fn set_level(level: Level) {
    LEVEL.store(level as u8, Ordering::Relaxed);
}

/// Also writes everything that is told to a file from now on.
pub fn save(path: &Path) -> io::Result<()> {
    let file = File::create(path)?;
    STORY.lock().unwrap_or_else(PoisonError::into_inner).file = Some(file);
    Ok(())
}

/// The last lines, the oldest first.
pub fn recent() -> Vec<Entry> {
    STORY.lock().unwrap_or_else(PoisonError::into_inner).recent.iter().cloned().collect()
}

pub fn shows(level: Level) -> bool {
    level as u8 <= LEVEL.load(Ordering::Relaxed)
}

pub fn has_colors() -> bool {
    COLORS.load(Ordering::Relaxed)
}

/// Columns of the terminal.
pub fn width() -> usize {
    const USUAL: usize = 120;
    let set = || std::env::var("COLUMNS").ok()?.parse().ok();
    host::width().or_else(set).unwrap_or(USUAL)
}

/// Text in a color, which has to be reset after it.
pub fn paint(out: &mut String, (r, g, b): Color, text: &str) {
    write!(out, "\x1b[38;2;{r};{g};{b}m{text}").expect("strings take everything");
}

/// Whether this is the first time that something is told.
pub fn is_new(message: &str) -> bool {
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    !seen.contains(message) && seen.insert(message.to_string())
}

pub fn log(level: Level, part: Part, message: Arguments) {
    if shows(level) {
        let mut story = STORY.lock().unwrap_or_else(PoisonError::into_inner);
        for entry in story.add(START.elapsed(), level, part, message.to_string()) {
            story.write(entry);
        }
    }
}

/// Has to be called before the emulator ends, as a line may still wait to be told how often it came.
pub fn finish() {
    let mut story = STORY.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = story.repeated(START.elapsed()) {
        story.write(entry);
    }
}

impl Story {
    /// The lines to write for a message, which are none if it is the same as the last one.
    fn add(&mut self, time: Duration, level: Level, part: Part, message: String) -> Vec<Entry> {
        /// Something that never stops shows that it goes on.
        const MOST_REPEATS: u64 = 1000;
        let new = (level, part, message);
        if self.last.as_ref() == Some(&new) {
            self.repeats += 1;
            return if self.repeats == MOST_REPEATS { self.repeated(time).into_iter().collect() } else { Vec::new() };
        }
        let before = self.repeated(time);
        self.last = Some(new.clone());
        before.into_iter().chain([Entry { time, level, part, message: new.2 }]).collect()
    }

    fn repeated(&mut self, time: Duration) -> Option<Entry> {
        let repeats = std::mem::take(&mut self.repeats);
        let (level, part, _) = self.last.as_ref().filter(|_| repeats != 0)?;
        let message = if repeats == 1 { "... once more".into() } else { format!("... {repeats} more times") };
        Some(Entry { time, level: *level, part: *part, message })
    }

    fn write(&mut self, entry: Entry) {
        let text = |colors| line(entry.time, entry.level, entry.part, &entry.message, colors) + "\n";
        // There is nowhere to tell that telling failed.
        let _ = std::io::stderr().lock().write_all(text(has_colors()).as_bytes());
        if let Some(file) = &mut self.file {
            let _ = file.write_all(text(false).as_bytes());
        }
        if self.recent.len() == RECENT {
            self.recent.pop_front();
        }
        self.recent.push_back(entry);
    }
}

fn line(time: Duration, level: Level, part: Part, message: &str, colors: bool) -> String {
    let seconds = time.as_secs();
    let time = format!("{:02}:{:02}:{:02}.{:03}", seconds / 3600, seconds / 60 % 60, seconds % 60, time.subsec_millis());
    let (letter, color) = level_color(level);
    let name = format!("{:<8}", format!("{part:?}"));
    // Programs may write anything, also what would control the terminal.
    let message: String = message.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect();
    if !colors {
        return format!("{time} |{letter}| {name} {message}");
    }
    let mut out = String::new();
    paint(&mut out, DIM, &time);
    paint(&mut out, color, &format!(" |{letter}| "));
    paint(&mut out, part_color(part), &name);
    out.push(' ');
    match level {
        Level::Error | Level::Warning => paint(&mut out, color, &message),
        _ => highlight(&mut out, &message),
    }
    out.push_str("\x1b[0m");
    out
}

/// How a level is shown, by its letter and in which color.
pub fn level_color(level: Level) -> (&'static str, Color) {
    match level {
        Level::Error => ("E", (255, 70, 70)),
        Level::Warning => ("W", (255, 190, 50)),
        Level::Info => ("I", (90, 220, 120)),
        Level::Debug => ("D", (150, 150, 165)),
    }
}

pub fn part_color(part: Part) -> Color {
    match part {
        Part::App => (255, 85, 85),
        Part::Loader => (255, 150, 80),
        Part::Kernel => (190, 140, 255),
        Part::Service => (90, 170, 255),
        Part::Files => (230, 210, 120),
        Part::Gpu => (80, 225, 200),
        Part::Shader => (255, 120, 200),
        Part::Display => (120, 200, 255),
        Part::Sound => (160, 230, 90),
        Part::Input => (235, 150, 235),
        Part::Network => (255, 160, 120),
        Part::Speed => (90, 235, 235),
        Part::Guest => (240, 240, 240),
    }
}

/// Numbers and quoted names stand out from the rest.
fn highlight(out: &mut String, message: &str) {
    let mut in_quotes = false;
    for piece in message.split_inclusive(' ') {
        let quotes = piece.matches('"').count();
        let special = in_quotes || quotes > 0 || piece.starts_with(|c: char| c.is_ascii_digit());
        in_quotes ^= quotes % 2 == 1;
        paint(out, if special { VALUE } else { TEXT }, piece);
    }
}

#[macro_export]
macro_rules! error {
    ($part:ident, $($text:tt)*) => { $crate::log($crate::Level::Error, $crate::Part::$part, format_args!($($text)*)) };
}

#[macro_export]
macro_rules! warn {
    ($part:ident, $($text:tt)*) => { $crate::log($crate::Level::Warning, $crate::Part::$part, format_args!($($text)*)) };
}

#[macro_export]
macro_rules! info {
    ($part:ident, $($text:tt)*) => { $crate::log($crate::Level::Info, $crate::Part::$part, format_args!($($text)*)) };
}

#[macro_export]
macro_rules! debug {
    ($part:ident, $($text:tt)*) => { $crate::log($crate::Level::Debug, $crate::Part::$part, format_args!($($text)*)) };
}

/// Tells something only the first time. Not for places that run very often.
#[macro_export]
macro_rules! once {
    ($level:ident, $part:ident, $($text:tt)*) => {
        if $crate::shows($crate::Level::$level) {
            let text = format!($($text)*);
            if $crate::is_new(&text) {
                $crate::log($crate::Level::$level, $crate::Part::$part, format_args!("{text}"));
            }
        }
    };
}

#[cfg(windows)]
mod host {
    use std::ffi::c_void;

    const STDERR: u32 = -12i32 as u32;
    const VIRTUAL_TERMINAL: u32 = 4;

    /// Size, cursor, attributes, the window as left, top, right and bottom, and the largest window.
    type ScreenInfo = [i16; 11];

    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
        fn GetConsoleScreenBufferInfo(handle: *mut c_void, info: *mut ScreenInfo) -> i32;
    }

    /// Consoles of Windows take color codes only when asked to. Other terminals always do.
    pub fn enable_colors() -> bool {
        let mut mode = 0;
        // SAFETY: these take any handle, and `mode` outlives the calls.
        unsafe {
            let handle = GetStdHandle(STDERR);
            GetConsoleMode(handle, &mut mode) == 0 || SetConsoleMode(handle, mode | VIRTUAL_TERMINAL) != 0
        }
    }

    pub fn width() -> Option<usize> {
        let mut info = [0; 11];
        // SAFETY: `info` has the size and alignment of the structure that is filled in.
        let known = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STDERR), &mut info) } != 0;
        known.then(|| (info[7] - info[5] + 1).max(0) as usize)
    }
}

#[cfg(not(windows))]
mod host {
    pub fn enable_colors() -> bool {
        true
    }

    pub fn width() -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let time = Duration::from_millis(3_723_004);
        let plain = line(time, Level::Info, Part::Gpu, "New target of 1280x720", false);
        assert_eq!(plain, "01:02:03.004 |I| Gpu      New target of 1280x720");
        let colored = line(time, Level::Info, Part::Gpu, "Loading \"Super Haxagon\" now", true);
        assert!(colored.contains("\x1b[38;2;255;205;110m\"Super ") && colored.contains("\x1b[38;2;255;205;110mHaxagon\" "));
        assert!(colored.contains("\x1b[38;2;215;215;220mnow") && colored.ends_with("\x1b[0m"));
    }

    #[test]
    fn programs_cannot_control_the_terminal() {
        let text = line(Duration::ZERO, Level::Info, Part::Guest, "\x1b[2Jhi\x07", false);
        assert!(!text.contains(['\x1b', '\x07']) && text.contains("[2Jhi"));
    }

    #[test]
    fn repeats_are_counted() {
        let mut story = Story { file: None, recent: VecDeque::new(), last: None, repeats: 0 };
        let mut tell = |message: &str| -> Vec<String> {
            let told = story.add(Duration::ZERO, Level::Info, Part::App, message.into());
            told.into_iter().map(|e| e.message).collect()
        };
        assert_eq!(tell("a"), ["a"]);
        assert!(tell("a").is_empty() && tell("a").is_empty());
        assert_eq!(tell("b"), ["... 2 more times", "b"]);
        assert_eq!(tell("a"), ["a"]);
    }

    #[test]
    fn once() {
        assert!(is_new("a file"));
        assert!(!is_new("a file"));
    }
}
