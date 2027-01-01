// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/launch.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! Loading programs from the host, and going from one homebrew program to the next.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use renegaderender::{AheadRenderer, Builder, Gpu, GpuRenderer};
use renegadekernel::{End, EngineKind, Frame, NetworkAccess, Process, User};
use renegadelog::counts;
use renegadeloader::{addon, package, update};

use crate::accounts::Accounts;
use crate::backups;
use crate::data;
use crate::cheats;
use crate::extras::Extras;
use crate::library;
use crate::mods::Mods;
use crate::sound::Sound;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const CARD: &str = "sdmc:/";

pub struct Launcher {
    engine: EngineKind,
    path: PathBuf,
    /// The folder that is the SD card.
    card: PathBuf,
    /// Path of the first homebrew program on the card, and whether it is the one running.
    home: String,
    at_home: bool,
    /// Shared by all programs.
    pub gpu: Option<Gpu>,
    /// Makes pipelines, and remembers them for next time.
    builder: Option<Arc<Builder>>,
    sound: Option<Sound>,
    network: NetworkAccess,
    /// Who can play, the one who does first.
    pub users: Vec<User>,
    pub miis: Vec<renegadekernel::Mii>,
    /// Gets them when a program changed some.
    pub tell_miis: Option<renegadekernel::MiiListener>,
}

impl Launcher {
    pub fn new(
        path: PathBuf,
        card: Option<PathBuf>,
        engine: EngineKind,
        sound: Option<Sound>,
        network: NetworkAccess,
        gpu: Option<Gpu>,
    ) -> Result<Launcher> {
        let path = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        let card = match card {
            Some(card) => card.canonicalize().map_err(|e| format!("{}: {e}", card.display()))?,
            None => card_of(&path).to_path_buf(),
        };
        let inside = path.strip_prefix(&card).map_err(|_| "the program is not inside the SD card folder")?;
        let parts: Vec<_> = inside.iter().map(|p| p.to_string_lossy()).collect();
        let home = format!("{CARD}{}", parts.join("/"));
        let builder = gpu.as_ref().map(|g| Builder::open(g.device.clone(), &data::cache("shaders", &path)));
        Ok(Launcher { engine, path, card, home, at_home: true, gpu, builder, sound, network, users: Accounts::default().users(), miis: Vec::new(), tell_miis: None })
    }

    /// Makes ready what is known from earlier. Tells how many shaders of how many are done, and stops on `false`.
    pub fn prepare(&self, mut tell: impl FnMut(usize, usize) -> bool) {
        let Some(builder) = &self.builder else { return };
        let (start, mut count) = (Instant::now(), 0);
        builder.finish(|done, all| {
            count = all;
            tell(done, all)
        });
        if count != 0 {
            renegadelog::info!(Shader, "Compiled {count} known pipelines in {} ms", start.elapsed().as_millis());
        }
    }

    fn is_game(&self) -> bool {
        self.path.is_dir() || is_package(&self.path)
    }

    /// Goes back to the first program, for starting it again.
    pub fn go_home(&mut self) {
        self.at_home = true;
    }

    pub fn first(&self) -> Result<Process> {
        if self.is_game() {
            load_game(&self.path, self.engine).map(|p| self.connect(p, &self.path))
        } else {
            self.homebrew(&self.path, &format!("\"{}\"", self.home))
        }
    }

    /// The program to run once `p` has ended: the one it asked for, or the first one again after that.
    pub fn after(&mut self, p: &Process, end: &End) -> Result<Option<Process>> {
        self.miis = p.miis().to_vec();
        if *end != End::Exited || self.is_game() {
            return Ok(None);
        }
        // Homebrew that does not choose leaves its own path there or nothing.
        if let Some((path, arguments)) = p.next_program().filter(|(path, _)| *path != self.home) {
            let inside = path.strip_prefix(CARD).unwrap_or(&path);
            if inside.split('/').any(|part| part == ".." || part.contains(['\\', ':'])) {
                return Err(format!("the program asked to start {path:?}, which is not on the SD card").into());
            }
            self.at_home = false;
            return self.homebrew(&self.card.join(inside.trim_start_matches('/')), &arguments).map(Some);
        }
        if self.at_home {
            return Ok(None);
        }
        self.at_home = true;
        self.first().map(Some)
    }

    fn homebrew(&self, path: &Path, arguments: &str) -> Result<Process> {
        let file = read(path)?;
        match renegadeloader::title(&file) {
            Some(t) => renegadelog::info!(Loader, "Loading \"{}\" {} by {}", t.name, t.version, t.author),
            None => renegadelog::info!(Loader, "Loading \"{}\"", path.display()),
        }
        let module = renegadeloader::load(&file).map_err(|e| format!("{}: {e}", path.display()))?;
        let process = Process::homebrew(&module, self.card.clone(), arguments, self.engine)?;
        Ok(self.connect(process, path))
    }

    fn connect(&self, mut process: Process, path: &Path) -> Process {
        process.set_code_cache(data::cache("code", path));
        process.remember_reads(&data::cache("reads", path));
        if let Some(gpu) = self.gpu.clone() {
            let builder = self.builder.clone().unwrap_or_else(|| Builder::new(gpu.device.clone()));
            process.set_renderer(match AheadRenderer::with(gpu.device.clone(), gpu.queue.clone(), builder.clone()) {
                Some(renderer) => Box::new(renderer),
                None => Box::new(GpuRenderer::with(gpu.device, gpu.queue, builder)),
            });
        }
        process.set_users(self.users.clone());
        process.set_miis(self.miis.clone());
        if let Some(tell) = self.tell_miis.clone() {
            process.on_miis(tell);
        }
        process.set_network(self.network);
        if let Some(sound) = &self.sound {
            process.set_speaker(sound.speaker());
        }
        process
    }
}

/// The folder that is the card if nobody says. Cards have programs in a `switch` folder and their data beside it, and
/// downloads are often packed the same way. Otherwise it is the program's own folder.
fn card_of(program: &Path) -> &Path {
    let folder = program.parent().unwrap_or(program);
    let switch = program.ancestors().skip(1).find(|f| f.file_name().is_some_and(|n| n.eq_ignore_ascii_case("switch")));
    // A whole drive is more than a program should see.
    switch.and_then(Path::parent).filter(|f| f.parent().is_some()).unwrap_or(folder)
}

/// Makes sure that a frame has its pixels.
pub fn fetch(gpu: &Gpu, frame: &mut Frame) {
    if let Some((pixels, size)) = frame.image.as_ref().and_then(|shown| gpu.read(&shown.image)) {
        frame.fill(pixels, size);
    }
}

/// How a program ran in the last second.
#[derive(Clone, Copy, Default)]
pub struct Speed {
    /// Frames each second.
    pub rate: f64,
    pub longest: Duration,
    /// Draws for each frame.
    pub draws: u64,
    /// How fast the program itself is, in percent of what it should be.
    pub percent: u32,
}

/// Tells how a program runs, and what it writes.
pub struct Monitor {
    start: Instant,
    since: Instant,
    /// Frames and draws until then, and when the last frame came.
    before: (u64, u64),
    last: (u64, Instant),
    longest: Duration,
    /// All frames, also those of earlier programs.
    total: u64,
    pub speed: Speed,
    /// Frames of the program until then, also those that were left out.
    passed: u64,
    /// What was told last about the speed, and when.
    told: Option<(f64, Instant)>,
    /// The start of a line that is not complete.
    text: Vec<u8>,
    standstill: crate::standstill::Standstill,
}

impl Default for Monitor {
    fn default() -> Monitor {
        let now = Instant::now();
        Monitor {
            start: now,
            since: now,
            before: (0, 0),
            last: (0, now),
            longest: Duration::ZERO,
            total: 0,
            speed: Speed::default(),
            passed: 0,
            told: None,
            text: Vec::new(),
            standstill: Default::default(),
        }
    }
}

impl Monitor {
    /// Has to be called often.
    pub fn update(&mut self, p: &mut Process) {
        const PERIOD: Duration = Duration::from_secs(1);
        const LONGEST_LINE: usize = 1000;
        self.text.append(&mut p.output);
        while let Some(end) = self.text.iter().position(|&b| b == b'\n').or((self.text.len() > LONGEST_LINE).then_some(LONGEST_LINE)) {
            let line: Vec<u8> = self.text.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            if !line.trim().is_empty() {
                renegadelog::info!(Guest, "{}", line.trim_end());
            }
        }
        let (now, frames) = (Instant::now(), p.frame().1);
        if frames < self.last.0 {
            // Another program.
            (self.since, self.before, self.last) = (now, (0, counts::DRAWS.get()), (0, now));
            (self.longest, self.told) = (Duration::ZERO, None);
        }
        if frames != self.last.0 {
            if self.last.0 == 0 {
                renegadelog::info!(Display, "First picture, {}x{}", p.frame().0.width, p.frame().0.height);
            } else {
                self.longest = self.longest.max(now - self.last.1);
            }
            self.total += frames - self.last.0;
            self.last = (frames, now);
        }
        let time = now - self.since;
        if time >= PERIOD {
            let (new, draws) = (frames - self.before.0, counts::DRAWS.get());
            let (passed, interval) = p.progress();
            // It cannot be faster than the screen.
            let part = passed.saturating_sub(self.passed) as f64 * interval as f64 / (60.0 * time.as_secs_f64());
            self.passed = passed;
            self.speed = Speed {
                rate: new as f64 / time.as_secs_f64(),
                longest: self.longest,
                draws: (draws - self.before.1).checked_div(new).unwrap_or(0),
                percent: (part * 100.0).round().min(100.0) as u32,
            };
            // The first second also has the start in it.
            if self.before.0 != 0 {
                self.tell(now);
            }
            (self.since, self.before, self.longest) = (now, (frames, draws), Duration::ZERO);
            if self.last.0 != 0 {
                // Somebody reads or chooses something, which takes as long as it takes.
                if p.screen().is_none() && p.question().is_none() {
                    self.standstill.look(p, self.last.1, now);
                }
            }
        }
    }

    /// Only what is news: another speed, or a frame that took much longer than the others.
    fn tell(&mut self, now: Instant) {
        const DIFFERENT: f64 = 0.15;
        const RARELY: Duration = Duration::from_secs(60);
        const STUTTER: u32 = 3;
        const SHORT: Duration = Duration::from_millis(50);
        let Speed { rate, longest, draws, percent } = self.speed;
        let usual = Duration::from_secs_f64(1.0 / rate.max(1.0));
        let is_new = match self.told {
            Some((told, at)) => (rate - told).abs() > told.max(5.0) * DIFFERENT || now - at > RARELY,
            None => true,
        };
        if is_new {
            self.told = Some((rate, now));
            renegadelog::info!(Speed, "{rate:.1} FPS, {draws} draws a frame, longest frame {} ms, {percent} % speed", longest.as_millis());
        } else if longest > SHORT.max(usual * STUTTER) {
            renegadelog::info!(Speed, "A frame took {} ms", longest.as_millis());
        } else {
            renegadelog::debug!(Speed, "Still {rate:.1} FPS, {draws} draws a frame, longest frame {} ms, {percent} % speed", longest.as_millis());
        }
    }

    /// Time that passes now does not count.
    pub fn pause(&mut self) {
        let now = Instant::now();
        (self.since, self.last.1, self.longest) = (now, now, Duration::ZERO);
        self.before = (self.last.0, counts::DRAWS.get());
    }

    /// Sums up everything at the end.
    pub fn finish(&self) {
        let time = self.start.elapsed();
        let (minutes, seconds) = (time.as_secs() / 60, time.as_secs() % 60);
        let rate = self.total as f64 / time.as_secs_f64();
        renegadelog::info!(Speed, "Ran for {minutes}:{seconds:02}, {} frames, {rate:.1} FPS on average", self.total);
        let [shaders, pipelines, textures, draws, requests] =
            [&counts::SHADERS, &counts::PIPELINES, &counts::TEXTURES, &counts::DRAWS, &counts::REQUESTS].map(|c| c.get());
        renegadelog::info!(Gpu, "{draws} draws, {shaders} shaders, {pipelines} pipelines, {textures} texture uploads");
        renegadelog::info!(Service, "{requests} requests answered");
    }
}

/// Tells how a program came to its end, with everything that helps to find out why if it was a bad one.
pub fn report(process: &Process, end: &End) {
    if !matches!(end, End::Exited | End::TimedOut) {
        process.report().iter().for_each(|line| renegadelog::error!(Kernel, "{line}"));
    }
}

pub fn describe(process: &Process, end: &End) -> String {
    match *end {
        End::Exited => "the program ended".into(),
        End::TimedOut => "time limit reached".into(),
        End::Deadlock => "every guest thread is waiting for ever".into(),
        End::Aborted { reason, pc } => format!("the guest aborted with {reason:#x} at {}", process.locate(pc)),
        End::MissingCall { number, pc } => {
            format!("supervisor call {number:#x} is not implemented, used at {}", process.locate(pc))
        }
        End::Crashed { stop, pc, lr } => {
            format!("{stop:x?} at {}, called from {}", process.locate(pc), process.locate(lr))
        }
    }
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()).into())
}

/// Whether a file is a game in the form it is sold in.
fn is_package(path: &Path) -> bool {
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(kind.as_str(), "nsp" | "xci" | "nca")
}

/// Starts a game: a package, a folder with `exefs` and `romfs` inside, or the `exefs` folder itself.
fn load_game(path: &Path, engine: EngineKind) -> Result<Process> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    renegadelog::info!(Loader, "Loading \"{name}\"");
    let package = if path.is_dir() {
        package::open_folder(path).map_err(|e| format!("{name}: {e}"))?
    } else {
        package::open(path).map_err(|e| format!("{name}: {e}"))?
    };
    if package.is_update() {
        return Err(format!("{name} is an update. Put it next to its game, as in game.nsp and game.update.nsp").into());
    }
    let extras = library::id_of(path).map(Extras::of);
    let mut package = match extras.as_ref().and_then(|e| e.update(path)) {
        Some(file) => {
            renegadelog::info!(Loader, "With the update \"{}\"", file.display());
            update::apply(package, &file).map_err(|e| format!("{}: {e}", file.display()))?
        }
        None => package,
    };
    let mods = Mods::of(&mut package)?;
    let find = |name: &str| package.programs.iter().find(|p| p.0 == name).map(|p| p.1.bytes(0, p.1.size()));
    let npdm = find("main.npdm").ok_or("the game has no main.npdm")??;
    let npdm = renegadeloader::npdm(&npdm).map_err(|e| format!("main.npdm: {e}"))?;
    let subsdks = (0..10).map(|i| format!("subsdk{i}"));
    let names = ["rtld".to_string(), "main".to_string()].into_iter().chain(subsdks).chain(["sdk".to_string()]);
    let (mut modules, mut chosen) = (Vec::new(), Vec::new());
    for name in names {
        match find(&name) {
            Some(file) => {
                let mut module = renegadeloader::load(&file?).map_err(|e| format!("{name}: {e}"))?;
                if name == "main" {
                    chosen = cheats::of(&data::mods(npdm.program_id), &module.build_id);
                }
                mods.patch(&mut module, &name);
                modules.push(module);
            }
            None if name == "main" => return Err("the game has no main program".into()),
            None => {}
        }
    }
    let mut process = Process::application(&modules, &npdm, engine)?;
    process.set_cheats(chosen);
    // Each game has a folder of its own.
    let saves = data::saves().join(format!("{:016x}", npdm.program_id));
    renegadelog::info!(Files, "Saves are in \"{}\"", saves.display());
    match backups::keep(&saves, &data::backups().join(format!("{:016x}", npdm.program_id))) {
        Ok(true) => renegadelog::info!(Files, "Made a copy of the saves in \"{}\"", data::backups().display()),
        Ok(false) => {}
        Err(error) => renegadelog::warn!(Files, "The saves could not be copied: {error}"),
    }
    process.set_saves(saves);
    process.set_pages(renegadeloader::pages::of(path));
    match package.data {
        Some(data) => {
            renegadelog::info!(Loader, "Program {:016x} with {} MB of data", npdm.program_id, data.size() >> 20);
            process.set_data(data);
        }
        None => renegadelog::warn!(Loader, "Program {:016x} has no romfs, which most games need", npdm.program_id),
    }
    for file in extras.map(|e| e.add_ons(path)).unwrap_or_default() {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match addon::open(&file) {
            Ok(all) => {
                renegadelog::info!(Loader, "With {} add-ons from \"{name}\"", all.len());
                all.into_iter().for_each(|a| process.add_add_on(a.id, a.data));
            }
            // The game itself runs without it.
            Err(error) => renegadelog::warn!(Loader, "The add-on \"{name}\" is left out: {error}"),
        }
    }
    Ok(process)
}
