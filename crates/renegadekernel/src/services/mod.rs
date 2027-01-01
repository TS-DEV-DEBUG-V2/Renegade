// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/mod.rs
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

//! High-level system services. Command numbers and layouts follow Switchbrew.

mod account;
mod addons;
pub mod album;
mod applet;
mod archives;
mod attached;
pub mod audio;
mod cloud;
mod commands;
mod controllers;
mod device;
pub mod dock;
mod effects;
mod error_text;
mod extra;
mod files;
mod inline;
pub mod keyboard;
mod library;
mod modules;
pub mod miis;
pub mod motion;
pub mod npads;
pub mod display;
mod font;
mod fs;
pub mod gpu;
pub mod hid;
mod logger;
pub mod looks;
pub mod names;
mod near;
#[cfg(test)]
mod exchanged;
mod written;
pub mod net;
pub(crate) mod nv;
mod opus;
pub mod pace;
pub mod pages;
mod players;
pub mod region;
mod retail;
mod saves;
pub mod screens;
mod settings;
mod splitter;
mod symbols;
mod system;
mod time;
mod turns;
pub mod users;
pub mod vibration;
mod video;
mod films;
mod wordlist;
mod words;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use crate::ipc::{Reply, Request, Service, ServiceRef, UNKNOWN_COMMAND};
use crate::Process;

/// The system version Renegade presents.
pub const FIRMWARE: [u8; 3] = [19, 0, 1];

pub use controllers::Wanted;
pub use error_text::Trouble;
pub use players::Choosing;

/// Gets all Miis whenever a program changed some.
pub type MiiListener = std::sync::Arc<dyn Fn(&[miis::Mii]) + Send + Sync>;

/// State that services share.
pub struct System {
    pub sd: Option<PathBuf>,
    pub users: users::Users,
    pub miis: Vec<miis::Mii>,
    /// Hears of them when a program changed some.
    pub tell_miis: Option<MiiListener>,
    files: files::Known,
    /// Index of the shared memory that controllers are reported in.
    pub hid: Option<usize>,
    pub controller: hid::Controller,
    attitude: motion::Attitude,
    motors: vibration::Motors,
    pub npads: npads::Npads,
    pub dock: dock::Dock,
    pub samples: u64,
    pub font: Option<font::Fonts>,
    pub display: display::Display,
    pub nv: nv::Nv,
    pub audio: audio::Audio,
    pub net: net::Net,
    pub keyboard: keyboard::Keyboard,
    /// An answer that the program looks at.
    unchecked: Option<keyboard::Asked>,
    pub screens: screens::Screens,
    /// Web pages that came with the program.
    pub shelf: pages::Shelf,
    /// The folder on the host for what the program saves.
    pub saves: Option<PathBuf>,
    /// The program was already told which user started it.
    pub user_told: bool,
    /// What the program can read of what it came with.
    pub data: Option<std::sync::Arc<renegadeloader::data::Data>>,
    /// Add-ons of the program, by their whole number.
    pub add_ons: std::collections::BTreeMap<u64, std::sync::Arc<renegadeloader::data::Data>>,
}

impl System {
    pub fn new(gpu: gpu::Gpu) -> System {
        System {
            sd: None,
            users: Default::default(),
            miis: Vec::new(),
            tell_miis: None,
            files: Default::default(),
            hid: None,
            controller: Default::default(),
            attitude: Default::default(),
            motors: Default::default(),
            npads: Default::default(),
            dock: Default::default(),
            samples: 0,
            font: None,
            display: Default::default(),
            nv: nv::Nv::new(gpu),
            audio: Default::default(),
            net: Default::default(),
            keyboard: Default::default(),
            unchecked: None,
            screens: Default::default(),
            shelf: Default::default(),
            saves: None,
            user_told: false,
            data: None,
            add_ons: Default::default(),
        }
    }
}

/// A service whose commands need no state of their own.
struct Simple {
    name: &'static str,
    run: fn(&mut Process, &Request, &mut Reply) -> Result<(), u32>,
}

impl Service for Simple {
    fn name(&self) -> &'static str {
        self.name
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        (self.run)(p, request, reply)
    }
}

pub fn service_manager() -> ServiceRef {
    Rc::new(RefCell::new(Simple { name: "sm:", run: manager }))
}

fn manager(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const NOT_REGISTERED: u32 = 21 | 7 << 9;
    match request.command {
        // Register and detach the client.
        0 | 4 => Ok(()),
        1 => {
            let bytes = request.u64(0).to_le_bytes();
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(8);
            let name = String::from_utf8_lossy(&bytes[..end]).into_owned();
            if open(&name, reply) {
                renegadelog::once!(Info, Service, "Starting using \"{name}\"");
                Ok(())
            } else {
                renegadelog::warn!(Service, "There is no service {name:?} yet");
                Err(NOT_REGISTERED)
            }
        }
        // Homebrew asks this way whether a service is there at all.
        65100 => {
            let bytes = request.u64(0).to_le_bytes();
            let name = String::from_utf8_lossy(&bytes);
            reply.u8(open(name.trim_end_matches('\0'), &mut Reply::default()) as u8);
            Ok(())
        }
        _ => Err(UNKNOWN_COMMAND),
    }
}

fn open(name: &str, reply: &mut Reply) -> bool {
    match name {
        "set" => reply.service(Simple { name: "set", run: settings::settings }),
        "set:sys" => reply.service(Simple { name: "set:sys", run: settings::system }),
        "apm" | "apm:am" => reply.service(Simple { name: "apm", run: settings::performance }),
        "appletOE" => reply.service(Simple { name: "appletOE", run: applet::entry }),
        "appletAE" => reply.service(Simple { name: "appletAE", run: library::entry }),
        "ldr:ro" | "ro:1" => reply.service(modules::SERVICE),
        "ssl" | "ssl:s" => reply.service(Simple { name: "ssl", run: extra::encryption }),
        "hwopus" => reply.service(Simple { name: "hwopus", run: opus::service }),
        "audin:u" => reply.service(Simple { name: "audin", run: extra::microphones }),
        "nfp:user" | "nfp:sys" | "nfp:dbg" => reply.service(Simple { name: "nfp", run: extra::figures }),
        "nfc:user" | "nfc:sys" | "nfc:mf:u" => reply.service(Simple { name: "nfc", run: extra::tags }),
        "irs" => reply.service(Simple { name: "irs", run: extra::infrared }),
        "ldn:u" | "ldn:s" => reply.service(Simple { name: "ldn", run: extra::nearby }),
        "bcat:u" | "bcat:s" | "bcat:a" | "bcat:m" => reply.service(Simple { name: "bcat", run: extra::deliveries }),
        "nsd:u" | "nsd:a" => reply.service(Simple { name: "nsd", run: extra::server_names }),
        "caps:u" | "caps:su" | "caps:a" | "caps:c" => reply.service(Simple { name: "caps", run: album::run }),
        "mii:u" | "mii:e" => reply.service(Simple { name: "mii", run: miis::run }),
        "fatal:u" => reply.service(Simple { name: "fatal", run: extra::fatal }),
        "npns:u" | "npns:s" => reply.service(Simple { name: "npns", run: extra::notifications }),
        "nim:eca" | "nim:shp" => reply.service(Simple { name: "nim", run: extra::shop }),
        "ntc" => reply.service(Simple { name: "ntc", run: extra::network_time }),
        "erpt:c" | "srepo:u" | "srepo:a" => reply.service(Simple { name: "reports", run: extra::ignored }),
        "audout:u" => reply.service(Simple { name: "audout", run: audio::outputs }),
        "audren:u" => reply.service(Simple { name: "audren", run: audio::renderers }),
        "fsp-srv" => reply.service(Simple { name: "fsp-srv", run: fs::root }),
        "aoc:u" => reply.service(Simple { name: "aoc", run: addons::root }),
        "ectx:aw" => reply.service(Simple { name: "ectx", run: retail::error_context }),
        "pctl" | "pctl:a" | "pctl:s" | "pctl:r" => reply.service(Simple { name: "pctl", run: retail::parental_control }),
        "mm:u" => reply.service(Simple { name: "mm", run: retail::speeds }),
        "prepo:u" | "prepo:a" | "prepo:s" => reply.service(Simple { name: "prepo", run: retail::play_reports }),
        "friend:u" | "friend:a" => reply.service(Simple { name: "friend", run: retail::friends }),
        "ngct:u" | "ngct:s" => reply.service(Simple { name: "ngct", run: words::filter }),
        "ngc:u" => reply.service(Simple { name: "ngc", run: wordlist::root }),
        "hidbus" => reply.service(Simple { name: "hidbus", run: attached::root }),
        "olsc:u" => reply.service(Simple { name: "olsc", run: cloud::root }),
        "csrng" => reply.service(Simple { name: "csrng", run: device::random }),
        "lm" => reply.service(Simple { name: "lm", run: logger::root }),
        "hid" => reply.service(hid::Hid),
        "vi:m" | "vi:s" | "vi:u" => reply.service(Simple { name: "vi", run: display::root }),
        "nvdrv" | "nvdrv:a" | "nvdrv:s" | "nvdrv:t" => reply.service(nv::Driver),
        "pl:u" | "pl:s" => reply.service(Simple { name: "pl", run: font::root }),
        "acc:u0" | "acc:u1" | "acc:su" => reply.service(Simple { name: "acc", run: account::root }),
        "hid:sys" => reply.service(Simple { name: "hid:sys", run: device::controller_extras }),
        "ns:am2" | "ns:ec" | "ns:ro" | "ns:rt" | "ns:rid" | "ns:web" => {
            reply.service(Simple { name: "ns", run: device::titles })
        }
        "pdm:qry" => reply.service(Simple { name: "pdm:qry", run: device::play_time }),
        "ins:s" | "ins:r" => reply.service(Simple { name: "ins", run: device::notices }),
        "lbl" => reply.service(Simple { name: "lbl", run: device::backlight }),
        "clkrst" => reply.service(Simple { name: "clkrst", run: device::clocks }),
        "ncm" => reply.service(Simple { name: "ncm", run: device::content }),
        "spl:" => reply.service(Simple { name: "spl", run: device::security }),
        "usb:hs" | "usb:hs:a" => reply.service(Simple { name: "usb:hs", run: device::usb_host }),
        "psm" => reply.service(Simple { name: "psm", run: device::battery }),
        "ts" => reply.service(Simple { name: "ts", run: device::temperature }),
        "bsd:u" | "bsd:s" => reply.service(Simple { name: "bsd", run: net::sockets }),
        "sfdnsres" => reply.service(Simple { name: "sfdnsres", run: net::resolver }),
        "nifm:u" | "nifm:s" | "nifm:a" => reply.service(Simple { name: "nifm", run: net::network }),
        "time:u" | "time:s" | "time:a" => reply.service(Simple { name: "time", run: time::root }),
        _ => match system::find(name) {
            Some(service) => reply.services.push(service),
            None => return false,
        },
    }
    true
}
