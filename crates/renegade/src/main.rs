// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/main.rs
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

mod accounts;
mod apis;
mod app;
mod awake;
mod backups;
mod banner;
mod cheats;
mod clock;
mod data;
mod extras;
mod figures;
mod filters;
#[cfg(all(windows, target_arch = "x86_64"))]
mod heap;
mod imports;
mod input;
mod launch;
mod library;
mod lossless;
mod mods;
mod notes;
mod own;
mod png;
mod processor;
mod remote;
mod hurry;
mod players;
mod rumble;
mod sensors;
mod settings;
mod sound;
mod standstill;
mod states;
mod ui;
mod views;
mod web;

#[cfg(all(windows, target_arch = "x86_64"))]
#[global_allocator]
static HEAP: heap::Heap = heap::Heap;

use std::error::Error;
use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use launch::{describe, report, Launcher, Monitor};
use renegadekernel::{Controller, End, EngineKind, Frame};
use renegaderender::Gpu;
use remote::{Command, Remote};
use settings::{Behind, Detail, Network, Saved};
use sound::Sound;

const USAGE: &str = "usage: renegade [options] [file.nro, .nsp, .xci or game folder]

Without a file, the launcher opens. Games have to be decrypted already. A game folder has exefs and romfs inside.

  --sd <folder>            the SD card, by default the folder that the program is in
  --interpreter            do not use the JIT
  --cores <1 to 4>         how many of this computer's threads may run the program, by default as many as there is
                           room for
  --screenshot <file.png>  run for some seconds without a window and save the last picture
  --seconds <n>            how long that is, 5 by default
  --press <button>@<n>     then also press a button after n seconds, as in A@2.5, STICK-LEFT@3 or, for the
                           touchscreen, 640,360@4. Can be repeated
  --state <save|load>@<n>  save the moment after n seconds, or go back to it. Can be repeated
  --remote <file.txt>      take presses, picture <file.png> and quit from lines that are added to a file
  --every <n>[@second]     save a picture every n seconds too, maybe only from some second on
  --sound <file.wav>       save the sound to a file instead of playing it
  --network <off|local|open>  off by default. With local, programs can connect to others, but only this
                           computer can connect to them. With open, others can too
  --volume <0 to 100>      how loud it is
  --resolution <n>         how many times more pixels there are in each direction, as in 2 or 1.5. With --screenshot it
                           can be repeated, and 2@30 changes it after 30 seconds
  --behind <slow|auto|lag> what games do that are too slow: slow down, or lag, which leaves pictures out but keeps their
                           speed
  --speed <percent>[@second]  let time go faster or slower with --screenshot, maybe only from some second on
  --docked                 as if the console was in its dock, where games draw at 1080p
  --players <1 to 8>       how many people play here
  --fullscreen             start without a window frame
  --log-file <file.txt>    also write that to a file
  --api <name>             what WebGPU runs on: auto, vulkan, dx12, metal or opengl
  --log <quiet|normal|all> how much to tell in the terminal: only problems, what happens, or everything

Options that are not given are as in the launcher's settings. Saves, settings and pictures are in the user's data folder,
or where RENEGADE_DATA says.

Esc opens the menu, F3 shows the speed, F5 saves the moment and F9 goes back to it, Tab lets time go faster while it is held,
F11 changes to full screen and back, F12 saves a picture.

Four fingers on the screen, or Home or both sticks of a gamepad, open the menu as well. Keys and buttons can be chosen
in the launcher.";

const SLICE: Duration = Duration::from_millis(4);

fn main() -> ExitCode {
    // Without this, a crash would only show in the terminal, which closes with the program.
    std::panic::set_hook(Box::new(|info| {
        renegadelog::error!(App, "Renegade crashed: {info}");
        renegadelog::finish();
    }));
    let result = run();
    let code = match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            renegadelog::error!(App, "{error}");
            ExitCode::FAILURE
        }
    };
    renegadelog::finish();
    code
}

struct Script {
    file: PathBuf,
    length: Duration,
    presses: Vec<(Duration, Controller)>,
    remote: Option<Remote>,
    /// How often to save a picture, and from when on.
    every: Option<(Duration, Duration)>,
    /// Changes of the internal resolution, in percent.
    resolutions: Vec<(Duration, u32)>,
    /// When to save the state and when to go back to it, the earliest first.
    states: Vec<(Duration, states::Step)>,
}

fn run() -> Result<bool, Box<dyn Error>> {
    let mut engine = EngineKind::Best;
    let (mut level, mut network, mut volume) = (None, None, None);
    let (mut path, mut card, mut file, mut sound) = (None, None, None, None);
    let mut log_file = None;
    let mut fullscreen = false;
    let mut behind = None;
    let (mut docked, mut players) = (false, None);
    let mut length = Duration::from_secs(5);
    let mut presses = Vec::new();
    let (mut every, mut states) = (None, Vec::new());
    let mut api = None;
    let mut remote = None;
    let mut resolutions = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(USAGE);
        let text = |v: OsString| v.into_string().map_err(|_| USAGE);
        match arg.to_str() {
            Some("--network") => {
                network = Some(match text(value()?)?.as_str() {
                    "off" => Network::Off,
                    "local" => Network::Local,
                    "open" => Network::Open,
                    _ => return Err(USAGE.into()),
                })
            }
            Some("--log") => {
                level = Some(match text(value()?)?.as_str() {
                    "quiet" => Detail::Quiet,
                    "normal" => Detail::Normal,
                    "all" => Detail::All,
                    _ => return Err(USAGE.into()),
                })
            }
            Some("--volume") => volume = Some(text(value()?)?.parse::<u32>()?.min(100)),
            Some("--resolution") => resolutions.push(resolution(&text(value()?)?)?),
            Some("--fullscreen") => fullscreen = true,
            Some("--api") => api = Some(apis::named(&text(value()?)?).ok_or(USAGE)?),
            Some("--docked") => docked = true,
            Some("--speed") => hurry::Hurry::read(&text(value()?)?).ok_or(USAGE)?.start(),
            Some("--players") => {
                let count = text(value()?)?.parse().ok().filter(|n| (1..=8).contains(n)).ok_or(USAGE)?;
                players = Some(count);
            }
            Some("--behind") => behind = Some(Behind::named(&text(value()?)?).ok_or(USAGE)?),
            Some("--log-file") => log_file = Some(PathBuf::from(value()?)),
            Some("--cores") => {
                let count = text(value()?)?.parse().ok().filter(|n| (1..=4).contains(n)).ok_or(USAGE)?;
                renegadekernel::MOST_WORKERS.store(count, Ordering::Relaxed);
            }
            Some("--interpreter") => engine = EngineKind::Interpreter,
            Some("--sd") => card = Some(PathBuf::from(value()?)),
            Some("--screenshot") => file = Some(PathBuf::from(value()?)),
            Some("--sound") => sound = Some(PathBuf::from(value()?)),
            Some("--seconds") => length = seconds(&text(value()?)?)?,
            Some("--every") => every = Some(often(&text(value()?)?)?),
            Some("--state") => {
                let text = text(value()?)?;
                let (step, at) = states::step(&text).ok_or(USAGE)?;
                states.push((seconds(at)?, step));
            }
            Some("--remote") => remote = Some(Remote::new(PathBuf::from(value()?))),
            Some("--press") => presses.push(press(&text(value()?)?)?),
            Some(option) if option.starts_with("--") => return Err(USAGE.into()),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return Err(USAGE.into()),
        }
    }
    if let Some(file) = file {
        // The same for everyone, whatever the settings are.
        renegadelog::start(level.unwrap_or(Detail::Normal).level());
        renegadelog::often::start();
        save_log(log_file)?;
        greet(engine);
        sound::VOLUME.store(volume.unwrap_or(100), Ordering::Relaxed);
        renegadekernel::set_slow(behind.unwrap_or_default().slow());
        renegadekernel::set_docked(docked);
        let sound = sound.map(|path| open_sound(&path)).transpose()?;
        let network = network.unwrap_or(Network::Off).access();
        renegaderender::choose(api.unwrap_or_default(), None);
        let gpu = pollster::block_on(Gpu::open());
        if gpu.is_none() {
            renegadelog::error!(Gpu, "There is no usable GPU, so nothing in 3D will show");
        }
        let mut launcher = Launcher::new(path.ok_or(USAGE)?, card, engine, sound, network, gpu)?;
        launcher.miis = figures::miis(&Saved::load().settings.figures);
        return match run_script(launcher, Script { file, length, presses, every, remote, resolutions, states })? {
            Some((end, text)) if end != End::Exited => Err(format!("Stopped: {text}").into()),
            _ => goodbye(),
        };
    }
    renegadelog::start(level.unwrap_or(Detail::Normal).level());
    renegadelog::often::start();
    greet(engine);
    let prepared = data::prepare();
    if let Err(error) = &prepared {
        renegadelog::error!(Files, "The folder for saves cannot be used: {error}");
    }
    let mut saved = Saved::load();
    saved.give(|settings| {
        settings.log = level.unwrap_or(settings.log);
        settings.network = network.unwrap_or(settings.network);
        settings.volume = volume.unwrap_or(settings.volume);
        settings.resolution = resolutions.first().map_or(settings.resolution, |r: &(Duration, u32)| r.1);
        settings.fullscreen |= fullscreen;
        settings.api = api.unwrap_or(settings.api);
        settings.behind = behind.unwrap_or(settings.behind);
        settings.docked |= docked;
        settings.players = players.unwrap_or(settings.players);
    });
    renegadelog::set_level(saved.settings.log.level());
    save_log(log_file.or(prepared.is_ok().then(data::last_log)))?;
    renegadelog::info!(App, "Saves and settings are in \"{}\"", data::folder().display());
    let sound = sound.map(|path| open_sound(&path)).transpose()?;
    let direct = path.map(|path| app::Direct { path, card });
    app::run(saved, app::Options { direct, engine, sound })?;
    goodbye()
}

fn greet(engine: EngineKind) {
    if renegadelog::shows(renegadelog::Level::Info) && std::io::stderr().is_terminal() || renegadelog::has_colors() {
        banner::print(if engine == EngineKind::Interpreter { "Interpreter" } else { "JIT" });
    }
}

fn goodbye() -> Result<bool, Box<dyn Error>> {
    renegadelog::info!(App, "Goodbye");
    Ok(true)
}

fn save_log(file: Option<PathBuf>) -> Result<(), Box<dyn Error>> {
    let Some(file) = file else { return Ok(()) };
    Ok(renegadelog::save(&file).map_err(|e| format!("{}: {e}", file.display()))?)
}

fn open_sound(path: &Path) -> Result<Sound, Box<dyn Error>> {
    Ok(Sound::file(path).map_err(|e| format!("{}: {e}", path.display()))?)
}

fn seconds(text: &str) -> Result<Duration, Box<dyn Error>> {
    Ok(Duration::try_from_secs_f64(text.parse()?)?)
}

/// How often, and from when on.
fn often(text: &str) -> Result<(Duration, Duration), Box<dyn Error>> {
    let (every, from) = text.split_once('@').unwrap_or((text, "0"));
    Ok((seconds(every)?.max(Duration::from_millis(1)), seconds(from)?))
}

fn resolution(text: &str) -> Result<(Duration, u32), Box<dyn Error>> {
    let (times, at) = text.split_once('@').unwrap_or((text, "0"));
    Ok((seconds(at)?, (times.parse::<f32>()? * 100.0) as u32))
}

fn press(text: &str) -> Result<(Duration, Controller), Box<dyn Error>> {
    let (name, at) = text.split_once('@').ok_or(USAGE)?;
    Ok((seconds(at)?, remote::press(name)?))
}

/// Runs without a window. Returns how the program ended, or `None` if time ran out first.
fn run_script(mut launcher: Launcher, mut script: Script) -> Result<Option<(End, String)>, Box<dyn Error>> {
    launcher.prepare(|_, _| true);
    let mut slot = states::Slot::default();
    script.states.sort_by_key(|s| s.0);
    let mut process = launcher.first()?;
    let start = Instant::now();
    let (mut last, mut total) = (None, 0);
    let mut monitor = Monitor::default();
    let (mut pictures, mut taken) = (1, 1);
    let (mut kept, mut kept_bytes) = (Vec::new(), 0);
    let ended = loop {
        let now = start.elapsed();
        if script.every.is_some_and(|(every, from)| now >= from + every * pictures) {
            pictures += 1;
        }
        let is_time = pictures != taken;
        taken = pictures;
        // There may be no picture yet.
        if is_time && process.frame().0.width != 0 {
            let mut frame = process.frame().0.clone();
            let often = script.every.is_some_and(|(every, _)| every < Duration::from_secs(1));
            let at = if often { format!("{:06}", now.as_millis()) } else { now.as_secs().to_string() };
            let name = format!("{}-{at}.png", script.file.with_extension("").display());
            if often {
                // Disks are too slow for that many at once.
                if let Some(gpu) = &launcher.gpu {
                    launch::fetch(gpu, &mut frame);
                }
                // Nor has the memory room for all of them.
                const MOST_BYTES: usize = 1 << 30;
                kept_bytes += frame.pixels.len();
                if kept_bytes > MOST_BYTES {
                    save_picture(&launcher, &mut frame, Path::new(&name))?;
                } else {
                    kept.push((name, frame));
                }
            } else {
                save_picture(&launcher, &mut frame, Path::new(&name))?;
            }
        }
        if now >= script.length {
            break None;
        }
        let commands = script.remote.as_mut().map(|r| r.read(now)).unwrap_or_default();
        let mut quits = false;
        for command in commands {
            match command {
                Command::Press(controller) => script.presses.push((now, controller)),
                Command::Picture(file) => save_picture(&launcher, &mut process.frame().0.clone(), &file)?,
                Command::Quit => quits = true,
            }
        }
        if quits {
            break None;
        }
        if script.states.first().is_some_and(|s| s.0 <= now) {
            slot.take(script.states.remove(0).1, &mut process);
        }
        // It only stops for what cannot be done while it runs.
        let next = script.every.map_or(script.length, |(every, from)| (from + every * pictures).min(script.length));
        let end = process.run_visited(SLICE, &mut |p| {
            let now = start.elapsed();
            p.set_controller(remote::held(&script.presses, now));
            while let Some(due) = script.resolutions.iter().position(|r| r.0 <= now) {
                renegaderender::set_resolution(script.resolutions.remove(due).1);
            }
            monitor.update(p);
            now < next && script.states.first().is_none_or(|s| now < s.0) && script.remote.is_none()
        });
        if end != End::TimedOut {
            let (frame, count) = process.frame();
            if count != 0 {
                (last, total) = (Some(frame.clone()), total + count);
            }
            match launcher.after(&process, &end)? {
                Some(next) => {
                    process = next;
                    slot.forget();
                }
                None => {
                    report(&process, &end);
                    break Some((end.clone(), describe(&process, &end)));
                }
            }
        }
    };
    if ended.is_none() {
        let (frame, count) = process.frame();
        if count != 0 {
            (last, total) = (Some(frame.clone()), total + count);
        }
    }
    for (name, frame) in kept {
        std::fs::write(name, png::encode(frame.width, frame.height, &frame.pixels))?;
    }
    if ended.is_none() {
        let state = process.threads().into_iter().chain(process.report());
        state.for_each(|line| renegadelog::debug!(Kernel, "{line}"));
    }
    monitor.finish();
    println!("{total} frames shown");
    #[cfg(feature = "profile")]
    renegadecpu::jit::profile::print(start.elapsed());
    if let Some(mut frame) = last {
        save_picture(&launcher, &mut frame, &script.file)?;
    }
    Ok(ended)
}

fn save_picture(launcher: &Launcher, frame: &mut Frame, file: &Path) -> std::io::Result<()> {
    if let Some(gpu) = &launcher.gpu {
        launch::fetch(gpu, frame);
    }
    std::fs::write(file, png::encode(frame.width, frame.height, &frame.pixels))
}
