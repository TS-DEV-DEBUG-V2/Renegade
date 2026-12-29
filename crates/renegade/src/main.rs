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

mod app;
mod banner;
mod data;
mod input;
mod launch;
mod library;
mod png;
mod settings;
mod sound;
mod ui;

use std::error::Error;
use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use launch::{describe, report, Launcher, Monitor};
use renegadekernel::{button, Controller, End, EngineKind};
use renegaderender::Gpu;
use settings::{Detail, Network, Saved};
use sound::Sound;

const USAGE: &str = "usage: renegade [options] [file.nro, .nsp, .xci or game folder]

Without a file, the launcher opens. Games have to be decrypted already. A game folder has exefs and romfs inside.

  --sd <folder>            the SD card, by default the folder that the program is in
  --interpreter            do not use the JIT
  --screenshot <file.png>  run for some seconds without a window and save the last picture
  --seconds <n>            how long that is, 5 by default
  --press <button>@<n>     then also press a button after n seconds, as in A@2.5. Can be repeated
  --sound <file.wav>       save the sound to a file instead of playing it
  --network <off|local|open>  off by default. With local, programs can connect to others, but only this
                           computer can connect to them. With open, others can too
  --volume <0 to 100>      how loud it is
  --fullscreen             start without a window frame
  --log-file <file.txt>    also write that to a file
  --log <quiet|normal|all> how much to tell in the terminal: only problems, what happens, or everything

Options that are not given are as in the launcher's settings. Saves, settings and pictures are in the user's data folder,
or where RENEGADE_DATA says.

Esc opens the menu, F3 shows the speed, F11 changes to full screen and back, F12 saves a picture.

Four fingers on the screen, or Home or both sticks of a gamepad, open the menu as well. Keys and buttons can be chosen
in the launcher.";

/// How long a scripted button is held.
const PRESS_TIME: Duration = Duration::from_millis(120);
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
    presses: Vec<(Duration, u64)>,
}

fn run() -> Result<bool, Box<dyn Error>> {
    let mut engine = EngineKind::Best;
    let (mut level, mut network, mut volume) = (None, None, None);
    let (mut path, mut card, mut file, mut sound) = (None, None, None, None);
    let mut log_file = None;
    let mut fullscreen = false;
    let mut length = Duration::from_secs(5);
    let mut presses = Vec::new();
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
            Some("--fullscreen") => fullscreen = true,
            Some("--log-file") => log_file = Some(PathBuf::from(value()?)),
            Some("--interpreter") => engine = EngineKind::Interpreter,
            Some("--sd") => card = Some(PathBuf::from(value()?)),
            Some("--screenshot") => file = Some(PathBuf::from(value()?)),
            Some("--sound") => sound = Some(PathBuf::from(value()?)),
            Some("--seconds") => length = seconds(&text(value()?)?)?,
            Some("--press") => presses.push(press(&text(value()?)?)?),
            Some(option) if option.starts_with("--") => return Err(USAGE.into()),
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return Err(USAGE.into()),
        }
    }
    if let Some(file) = file {
        // The same for everyone, whatever the settings are.
        renegadelog::start(level.unwrap_or(Detail::Normal).level());
        save_log(log_file)?;
        greet(engine);
        sound::VOLUME.store(volume.unwrap_or(100), Ordering::Relaxed);
        let sound = sound.map(|path| open_sound(&path)).transpose()?;
        let network = network.unwrap_or(Network::Off).access();
        let gpu = pollster::block_on(Gpu::open());
        if gpu.is_none() {
            renegadelog::error!(Gpu, "There is no usable GPU, so nothing in 3D will show");
        }
        let launcher = Launcher::new(path.ok_or(USAGE)?, card, engine, sound, network, gpu)?;
        return match run_script(launcher, Script { file, length, presses })? {
            Some((end, text)) if end != End::Exited => Err(format!("Stopped: {text}").into()),
            _ => goodbye(),
        };
    }
    renegadelog::start(level.unwrap_or(Detail::Normal).level());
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
        settings.fullscreen |= fullscreen;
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

fn press(text: &str) -> Result<(Duration, u64), Box<dyn Error>> {
    let (name, at) = text.split_once('@').ok_or(USAGE)?;
    let button = match name.to_ascii_uppercase().as_str() {
        "A" => button::A,
        "B" => button::B,
        "X" => button::X,
        "Y" => button::Y,
        "L" => button::L,
        "R" => button::R,
        "ZL" => button::ZL,
        "ZR" => button::ZR,
        "PLUS" => button::PLUS,
        "MINUS" => button::MINUS,
        "LEFT" => button::LEFT,
        "UP" => button::UP,
        "RIGHT" => button::RIGHT,
        "DOWN" => button::DOWN,
        _ => return Err(format!("there is no button {name:?}").into()),
    };
    Ok((seconds(at)?, button))
}

/// Runs without a window. Returns how the program ended, or `None` if time ran out first.
fn run_script(mut launcher: Launcher, script: Script) -> Result<Option<(End, String)>, Box<dyn Error>> {
    let mut process = launcher.first()?;
    let start = Instant::now();
    let (mut last, mut total) = (None, 0);
    let mut monitor = Monitor::default();
    let ended = loop {
        let now = start.elapsed();
        if now >= script.length {
            break None;
        }
        let held = script.presses.iter().filter(|(at, _)| (*at..*at + PRESS_TIME).contains(&now));
        process.set_controller(Controller { buttons: held.fold(0, |b, p| b | p.1), ..Controller::default() });
        let end = process.run(SLICE);
        monitor.update(&mut process);
        if end != End::TimedOut {
            let (frame, count) = process.frame();
            if count != 0 {
                (last, total) = (Some(frame.clone()), total + count);
            }
            match launcher.after(&process, &end)? {
                Some(next) => process = next,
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
    if ended.is_none() {
        let state = process.threads().into_iter().chain(process.report());
        state.for_each(|line| renegadelog::debug!(Kernel, "{line}"));
    }
    monitor.finish();
    println!("{total} frames shown");
    #[cfg(feature = "profile")]
    renegadecpu::jit::profile::print(start.elapsed());
    if let Some(mut frame) = last {
        if let Some(gpu) = &launcher.gpu {
            launch::fetch(gpu, &mut frame);
        }
        std::fs::write(script.file, png::encode(frame.width, frame.height, &frame.pixels))?;
    }
    Ok(ended)
}
