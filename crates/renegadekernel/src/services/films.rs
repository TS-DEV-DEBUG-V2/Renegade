// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/films.rs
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

//! The parts of the chip that decode films and convert pictures, at work on a thread of their own. They see memory by
//! addresses that the driver gives out.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use renegadecpu::mem::Memory;
use renegadevideo::{Nvdec, Vic};

use super::gpu::{Gpu, Progress};

/// What a device does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Decoder,
    Converter,
    /// Single pictures. Programs that need it were not seen yet.
    Jpeg,
}

impl Kind {
    pub fn of(path: &str) -> Option<Kind> {
        match path {
            "/dev/nvhost-nvdec" => Some(Kind::Decoder),
            "/dev/nvhost-vic" => Some(Kind::Converter),
            "/dev/nvhost-nvjpg" => Some(Kind::Jpeg),
            _ => None,
        }
    }
}

/// Where memory objects are for these parts, which have 32 bits for addresses.
#[derive(Clone, Default)]
pub struct Places(BTreeMap<u32, Place>);

#[derive(Clone, Copy)]
struct Place {
    object: u32,
    size: u32,
    address: u64,
}

impl Places {
    /// Gives a memory object a place, or finds the one that it has.
    pub fn add(&mut self, object: u32, address: u64, size: u32) -> Option<u32> {
        const FIRST: u32 = 0x1000_0000;
        const LAST: u32 = 0xf000_0000;
        const ALIGNMENT: u32 = 0x1_0000;
        if let Some((&at, place)) = self.0.iter_mut().find(|p| p.1.object == object) {
            if place.size == size {
                place.address = address;
                return Some(at);
            }
            self.0.remove(&at);
        }
        let mut at = FIRST;
        for (&start, place) in &self.0 {
            if start - at >= size {
                break;
            }
            at = (start + place.size).checked_next_multiple_of(ALIGNMENT)?;
        }
        if size == 0 || at.checked_add(size)? > LAST {
            return None;
        }
        self.0.insert(at, Place { object, size, address });
        Some(at)
    }

    pub fn remove(&mut self, object: u32) {
        self.0.retain(|_, p| p.object != object);
    }

    fn find(&self, at: u64, size: usize) -> Option<u64> {
        let (&start, place) = self.0.range(..=u32::try_from(at).ok()?).next_back()?;
        let offset = at - start as u64;
        (offset + size as u64 <= place.size as u64).then_some(place.address + offset)
    }
}

/// Guest memory as these parts see it.
struct View<'a> {
    memory: &'a Memory,
    places: &'a Places,
}

impl renegadevideo::Memory for View<'_> {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.places.find(at, out.len()).is_some_and(|from| self.memory.read_bytes(from, out).is_ok())
    }

    fn write(&self, at: u64, data: &[u8]) -> bool {
        self.places.find(at, data.len()).is_some_and(|to| self.memory.write_forced(to, data).is_ok())
    }
}

enum Job {
    Run { device: u32, kind: Kind, words: Vec<u32>, places: Arc<Places>, points: Vec<(u32, u32)> },
    Close(u32),
}

#[derive(Default)]
pub struct Films {
    pub places: Arc<Places>,
    /// What the open devices are, by their syncpoints.
    pub devices: HashMap<u32, Kind>,
    unfinished: Arc<AtomicUsize>,
    worker: Option<(Sender<Job>, JoinHandle<()>)>,
}

impl Films {
    fn send(&mut self, gpu: &mut Gpu, job: Job) {
        let worker = self.worker.get_or_insert_with(|| {
            let (jobs, waiting) = channel();
            let ((memory, progress), unfinished) = (gpu.share(), self.unfinished.clone());
            let work = move || run(waiting, &memory, &progress, &unfinished);
            let thread = std::thread::Builder::new().name("films".into()).spawn(work);
            (jobs, thread.expect("the host has threads left"))
        });
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        // It only ends with the program.
        let _ = worker.0.send(job);
    }

    /// Runs lists of commands, one after the other. Then the syncpoints go up as often as said.
    pub fn submit(&mut self, gpu: &mut Gpu, device: u32, words: Vec<u32>, points: Vec<(u32, u32)>) {
        let Some(&kind) = self.devices.get(&device) else { return };
        points.iter().for_each(|&(id, _)| gpu.set_film(id, true));
        let places = self.places.clone();
        self.send(gpu, Job::Run { device, kind, words, places, points });
    }

    pub fn close(&mut self, gpu: &mut Gpu, device: u32) {
        self.devices.remove(&device);
        if self.worker.is_some() {
            self.send(gpu, Job::Close(device));
        }
    }

    pub fn is_busy(&self) -> bool {
        self.unfinished.load(Ordering::Acquire) != 0
    }
}

impl Drop for Films {
    fn drop(&mut self) {
        if let Some((jobs, thread)) = self.worker.take() {
            drop(jobs);
            let _ = thread.join();
        }
    }
}

/// A part with what it knows from the work before.
enum Part {
    Decoder(Box<Nvdec>),
    Converter(Box<Vic>),
    Jpeg,
}

impl Part {
    fn new(kind: Kind) -> Part {
        match kind {
            Kind::Decoder => Part::Decoder(Box::default()),
            Kind::Converter => Part::Converter(Box::default()),
            Kind::Jpeg => Part::Jpeg,
        }
    }

    fn run(&mut self, words: &[u32], view: &View) -> Result<(), String> {
        match self {
            Part::Decoder(decoder) => decoder.run(words, view),
            Part::Converter(converter) => converter.run(words, view),
            Part::Jpeg => Err("The part of the chip for JPEG pictures is not there yet".into()),
        }
    }
}

fn run(jobs: Receiver<Job>, memory: &Memory, progress: &Progress, unfinished: &AtomicUsize) {
    let mut parts: HashMap<u32, Part> = HashMap::new();
    // Something that is wrong with one picture is mostly wrong with all.
    let mut told = BTreeSet::new();
    for job in jobs {
        match job {
            Job::Run { device, kind, words, places, points } => {
                let part = parts.entry(device).or_insert_with(|| Part::new(kind));
                let view = View { memory, places: &places };
                let is_over = progress.quit.load(Ordering::Relaxed);
                if let Err(error) = if is_over { Ok(()) } else { part.run(&words, &view) } {
                    if told.insert(error.clone()) {
                        renegadelog::warn!(Gpu, "A film: {error}");
                    }
                }
                progress.finish_film(&points);
            }
            Job::Close(device) => drop(parts.remove(&device)),
        }
        unfinished.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_do_not_overlap() {
        let mut places = Places::default();
        let first = places.add(1, 0x1000, 0x2_0001).unwrap();
        let second = places.add(2, 0x9_0000, 0x1000).unwrap();
        assert_eq!((second - first, places.add(1, 0x1000, 0x2_0001)), (0x3_0000, Some(first)));
        assert_eq!(places.find(second as u64 + 0x10, 0x20), Some(0x9_0010));
        assert_eq!(places.find(second as u64 + 0xff0, 0x20), None);
        assert_eq!(places.find(first as u64 + 0x2_8000, 1), None);
        places.remove(1);
        assert_eq!((places.find(first as u64, 1), places.add(3, 0, 0x4_0000)), (None, Some(second + 0x1_0000)));
        assert_eq!(places.add(4, 0, 0x3_0000), Some(first));
        assert_eq!(places.add(5, 0, u32::MAX), None);
    }
}
