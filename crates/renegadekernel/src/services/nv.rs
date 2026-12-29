// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/nv.rs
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

//! `nvdrv`: the NVIDIA driver's devices: memory objects, GPU address spaces, channels and syncpoints.
//!
//! The GPU runs commands as soon as they are submitted, before the call returns.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use renegadecpu::mem::Memory;
use renegademaxwell::render::Renderer;
use renegademaxwell::{Channel, Entry, Host};

use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{Object, Process};

const NOT_IMPLEMENTED: u32 = 1;
const BAD_PARAMETER: u32 = 4;
const TIMEOUT: u32 = 5;
const NO_MEMORY: u32 = 6;
/// Settings of the driver that only consoles of developers have.
const NO_SETTING: u32 = 0x3_0006;
const NO_DEVICE: u32 = 0x7fff_ffff;
const MAX_ARGUMENTS: u64 = 0x1_0000;

const SMALL_PAGE: u64 = 0x1000;
const BIG_PAGE: u64 = 0x1_0000;
/// Where addresses for small and big pages come from.
const SMALL_AREA: (u64, u64) = (0x400_0000, 0x4_0000_0000);
const BIG_AREA: (u64, u64) = (0x4_0000_0000, 0x20_0000_0000);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Device {
    Map,
    Control,
    GpuControl,
    /// With the index of what it stands for.
    Space(usize),
    Channel(usize),
}

#[derive(Default)]
struct MapObject {
    size: u32,
    address: u64,
    align: u32,
    kind: u8,
    heap: u32,
    references: u32,
}

/// Part of a GPU address space with memory behind it.
#[derive(Clone, Copy)]
struct Mapping {
    size: u64,
    address: u64,
}

#[derive(Default)]
struct Space {
    /// Reserved ranges, with their sizes.
    reserved: BTreeMap<u64, u64>,
    mappings: BTreeMap<u64, Mapping>,
}

impl Space {
    fn find(&self, size: u64, page: u64, align: u64) -> Option<u64> {
        let (start, end) = if page > SMALL_PAGE { BIG_AREA } else { SMALL_AREA };
        let align = align.max(page).checked_next_power_of_two()?;
        let mut at = start.checked_next_multiple_of(align)?;
        loop {
            let last = at.checked_add(size).filter(|&e| e <= end)?;
            let taken = |(&s, &size): (&u64, &u64)| (s + size > at).then_some(s + size);
            let reserved = self.reserved.range(..last).next_back().and_then(taken);
            let mapped = self.mappings.range(..last).next_back().and_then(|(s, m)| taken((s, &m.size)));
            match reserved.max(mapped) {
                Some(next) => at = next.checked_next_multiple_of(align)?,
                None => return Some(at),
            }
        }
    }

    /// Removes the memory behind a range, keeping what is outside of it.
    fn unmap(&mut self, start: u64, size: u64) {
        let end = start + size;
        let touched: Vec<_> =
            self.mappings.range(..end).rev().take_while(|(&s, m)| s + m.size > start).map(|(&s, &m)| (s, m)).collect();
        for (s, m) in touched {
            self.mappings.remove(&s);
            if s < start {
                self.mappings.insert(s, Mapping { size: start - s, ..m });
            }
            if s + m.size > end {
                self.mappings.insert(end, Mapping { size: s + m.size - end, address: m.address + (end - s) });
            }
        }
    }

    fn map(&mut self, at: u64, mapping: Mapping) {
        self.unmap(at, mapping.size);
        self.mappings.insert(at, mapping);
    }

    /// Calls `each` with the guest address, position and length of every part of a range.
    fn walk(&self, at: u64, len: usize, mut each: impl FnMut(u64, usize, usize) -> bool) -> bool {
        let mut done = 0;
        while done < len {
            let at = at + done as u64;
            let Some((s, m)) = self.mappings.range(..=at).next_back().filter(|(&s, m)| at < s + m.size) else {
                return false;
            };
            let part = ((s + m.size - at) as usize).min(len - done);
            if !each(m.address + (at - s), done, part) {
                return false;
            }
            done += part;
        }
        true
    }
}

struct Syncpoints {
    values: [u32; Self::COUNT],
    /// What the values will be once all submitted work is done.
    targets: [u32; Self::COUNT],
    used: [bool; Self::COUNT],
}

impl Default for Syncpoints {
    fn default() -> Self {
        Syncpoints { values: [0; Self::COUNT], targets: [0; Self::COUNT], used: [false; Self::COUNT] }
    }
}

impl Syncpoints {
    const COUNT: usize = 192;

    fn allocate(&mut self) -> Option<u32> {
        // The first one means none.
        let id = (1..Self::COUNT).find(|&i| !self.used[i])?;
        self.used[id] = true;
        Some(id as u32)
    }

    fn value(&self, id: u32) -> u32 {
        self.values.get(id as usize).copied().unwrap_or(0)
    }

    fn increment(&mut self, id: u32) {
        if let Some(v) = self.values.get_mut(id as usize) {
            *v = v.wrapping_add(1);
        }
    }

    /// Whether a syncpoint got to a value, which may have wrapped around.
    fn reached(&self, id: u32, value: u32) -> bool {
        self.value(id).wrapping_sub(value) as i32 >= 0
    }
}

/// An event slot of the host controller.
#[derive(Clone, Copy, Default)]
struct Wait {
    event: Option<Object>,
    /// The syncpoint and value it waits for.
    fence: Option<(u32, u32)>,
}

struct Submitter {
    channel: Channel,
    space: Option<usize>,
    syncpoint: u32,
}

struct Clock(Instant);

impl Default for Clock {
    fn default() -> Self {
        Clock(Instant::now())
    }
}

impl Clock {
    /// Ticks of the GPU's 614.4 MHz clock.
    fn ticks(&self) -> u64 {
        (self.0.elapsed().as_nanos() * 384 / 625) as u64
    }
}

#[derive(Default)]
pub struct Nv {
    files: Vec<Option<Device>>,
    /// Handle 1 is the first one. Handles double as global ids.
    maps: Vec<Option<MapObject>>,
    spaces: Vec<Space>,
    channels: Vec<Option<Submitter>>,
    syncpoints: Syncpoints,
    waits: [Wait; Nv::SLOTS],
    /// Events that were asked for, by file and number.
    events: HashMap<(u32, u32), Object>,
    clock: Clock,
    pub renderer: Option<Box<dyn Renderer>>,
}

/// The rest of the system during a submission.
struct Bus<'a> {
    memory: &'a mut Memory,
    space: &'a Space,
    syncpoints: &'a mut Syncpoints,
    clock: &'a Clock,
    renderer: &'a mut Option<Box<dyn Renderer>>,
}

impl Bus<'_> {
    /// Where a range is in guest memory, if it is in one piece.
    fn piece(&self, at: u64, size: usize) -> Option<u64> {
        let mut start = None;
        let whole = self.space.walk(at, size, |from, done, _| from == *start.get_or_insert(from) + done as u64);
        start.filter(|_| whole)
    }
}

impl Host for Bus<'_> {
    fn read(&self, at: u64, out: &mut [u8]) -> bool {
        self.space.walk(at, out.len(), |from, to, len| self.memory.read_bytes(from, &mut out[to..to + len]).is_ok())
    }

    fn write(&mut self, at: u64, data: &[u8]) -> bool {
        let memory = &mut *self.memory;
        self.space.walk(at, data.len(), |to, from, len| {
            if let Some(renderer) = self.renderer {
                renderer.written(to, len as u64);
            }
            memory.write_forced(to, &data[from..from + len]).is_ok()
        })
    }

    fn increment_syncpoint(&mut self, id: u32) {
        self.syncpoints.increment(id);
    }

    fn time(&self) -> u64 {
        self.clock.ticks()
    }

    fn locate(&self, at: u64) -> Option<u64> {
        let mut found = None;
        self.space.walk(at, 1, |to, _, _| {
            found = Some(to);
            true
        });
        found
    }

    fn watch(&mut self, at: u64, size: usize) -> bool {
        self.piece(at, size).is_some_and(|from| self.memory.watch(from, size as u64))
    }

    fn unchanged(&self, at: u64, size: usize) -> bool {
        self.piece(at, size).is_some_and(|from| self.memory.unchanged(from, size as u64))
    }

    fn renderer(&mut self) -> Option<&mut dyn Renderer> {
        match self.renderer {
            Some(renderer) => Some(renderer.as_mut()),
            None => None,
        }
    }
}

impl Nv {
    /// Event slots, fewer than the host controller has.
    const SLOTS: usize = 32;

    fn map(&mut self, handle: u32) -> Option<&mut MapObject> {
        self.maps.get_mut((handle as usize).checked_sub(1)?)?.as_mut()
    }

    /// Guest address of a memory object.
    pub fn address(&self, handle: u32) -> Option<u64> {
        self.maps.get((handle as usize).checked_sub(1)?)?.as_ref().map(|m| m.address).filter(|&a| a != 0)
    }

    fn open(&mut self, path: &str) -> Option<u32> {
        let device = match path {
            "/dev/nvmap" => Device::Map,
            "/dev/nvhost-ctrl" => Device::Control,
            "/dev/nvhost-ctrl-gpu" => Device::GpuControl,
            "/dev/nvhost-as-gpu" => {
                self.spaces.push(Space::default());
                Device::Space(self.spaces.len() - 1)
            }
            "/dev/nvhost-gpu" => {
                let syncpoint = self.syncpoints.allocate()?;
                self.channels.push(Some(Submitter { channel: Channel::default(), space: None, syncpoint }));
                Device::Channel(self.channels.len() - 1)
            }
            _ => return None,
        };
        self.files.push(Some(device));
        Some(self.files.len() as u32)
    }

    fn close(&mut self, fd: u32) -> u32 {
        let slot = (fd as usize).checked_sub(1).and_then(|i| self.files.get_mut(i));
        match slot.and_then(Option::take) {
            Some(Device::Channel(i)) => {
                if let Some(channel) = self.channels[i].take() {
                    self.syncpoints.used[channel.syncpoint as usize] = false;
                }
            }
            Some(Device::Space(i)) => self.spaces[i] = Space::default(),
            Some(_) => {}
            None => return BAD_PARAMETER,
        }
        self.events.retain(|&(file, _), _| file != fd);
        0
    }

    fn device(&self, fd: u32) -> Option<Device> {
        self.files.get((fd as usize).checked_sub(1)?).copied().flatten()
    }

    fn map_command(&mut self, number: u32, a: &mut Arguments) -> u32 {
        match number {
            1 => {
                self.maps.push(Some(MapObject { size: a.get(0), references: 1, ..MapObject::default() }));
                a.set(4, self.maps.len() as u32);
            }
            3 => {
                let Some(map) = self.map(a.get(0)) else { return BAD_PARAMETER };
                map.references += 1;
                a.set(4, a.get(0));
            }
            4 => {
                let Some(map) = self.map(a.get(0)) else { return BAD_PARAMETER };
                map.heap = a.get(4);
                map.align = a.get(12);
                map.kind = a.get(16) as u8;
                map.address = a.get_u64(24);
            }
            5 => {
                const NOT_FREED: u32 = 1;
                let handle = a.get(0);
                let Some(map) = self.map(handle) else { return BAD_PARAMETER };
                map.references -= 1;
                let (address, size, left) = (map.address, map.size, map.references);
                a.set_u64(8, if left == 0 { address } else { 0 });
                a.set(16, size);
                a.set(20, if left == 0 { 0 } else { NOT_FREED });
                if left == 0 {
                    self.maps[handle as usize - 1] = None;
                }
            }
            9 => {
                let Some(map) = self.map(a.get(0)) else { return BAD_PARAMETER };
                let v = match a.get(4) {
                    1 => map.size,
                    2 => map.align,
                    4 => map.heap,
                    5 => map.kind as u32,
                    _ => return BAD_PARAMETER,
                };
                a.set(8, v);
            }
            14 if self.map(a.get(4)).is_some() => a.set(0, a.get(4)),
            14 => return BAD_PARAMETER,
            _ => return NOT_IMPLEMENTED,
        }
        0
    }

    fn space_command(&mut self, index: usize, number: u32, a: &mut Arguments) -> u32 {
        const FIXED: u32 = 1;
        const MODIFY: u32 = 0x100;
        match number {
            // Binding a channel.
            1 => {
                let Some(Device::Channel(i)) = self.device(a.get(0)) else { return BAD_PARAMETER };
                let Some(channel) = &mut self.channels[i] else { return BAD_PARAMETER };
                channel.space = Some(index);
            }
            2 => {
                let page = a.get(4) as u64;
                let size = a.get(0) as u64 * page;
                let space = &mut self.spaces[index];
                let wanted = a.get_u64(16);
                let at = if a.get(8) & FIXED != 0 { Some(wanted) } else { space.find(size, page, wanted) };
                let Some(at) = at.filter(|&at| size != 0 && at < BIG_AREA.1) else { return NO_MEMORY };
                space.reserved.insert(at, size);
                a.set_u64(16, at);
            }
            3 => {
                let (at, size) = (a.get_u64(0), a.get(8) as u64 * a.get(12) as u64);
                let space = &mut self.spaces[index];
                if space.reserved.remove(&at).is_none() {
                    return BAD_PARAMETER;
                }
                space.unmap(at, size);
            }
            5 => {
                self.spaces[index].mappings.remove(&a.get_u64(0));
            }
            // Only changes how memory is compressed, which nothing here does.
            6 if a.get(0) & MODIFY != 0 => {}
            6 => {
                let (offset, mut size, wanted) = (a.get_u64(16), a.get_u64(24), a.get_u64(32));
                let Some(map) = self.map(a.get(8)) else { return BAD_PARAMETER };
                let (address, whole) = (map.address, map.size as u64);
                if size == 0 {
                    size = whole.saturating_sub(offset);
                }
                if size == 0 || address == 0 || offset.checked_add(size).is_none_or(|end| end > whole) {
                    return BAD_PARAMETER;
                }
                let size = size.next_multiple_of(SMALL_PAGE);
                let page = if a.get(12) == 0 { BIG_PAGE } else { a.get(12) as u64 };
                let space = &mut self.spaces[index];
                let at = if a.get(0) & FIXED != 0 { Some(wanted) } else { space.find(size, page, page) };
                let Some(at) = at.filter(|&at| at < BIG_AREA.1) else { return NO_MEMORY };
                space.map(at, Mapping { size, address: address + offset });
                a.set_u64(32, at);
            }
            8 => {
                for (i, (page, (start, end))) in [(SMALL_PAGE, SMALL_AREA), (BIG_PAGE, BIG_AREA)].into_iter().enumerate() {
                    a.set_u64(16 + i * 24, start);
                    a.set_u64(24 + i * 24, page);
                    a.set_u64(32 + i * 24, (end - start) / page);
                }
                a.set(8, 48);
            }
            9 => {}
            // Changing many mappings, each with flags and kind, memory object, and three counts of big pages.
            0x14 => {
                const ENTRY: usize = 20;
                for i in 0..a.0.len() / ENTRY {
                    let [handle, offset, at, pages] = std::array::from_fn(|k| a.get(i * ENTRY + 4 + k * 4));
                    let [offset, at, size] = [offset, at, pages].map(|v| v as u64 * BIG_PAGE);
                    if handle == 0 {
                        self.spaces[index].unmap(at, size);
                        continue;
                    }
                    let Some(map) = self.map(handle) else { return BAD_PARAMETER };
                    if size == 0 || offset + size > (map.size as u64).next_multiple_of(BIG_PAGE) {
                        return BAD_PARAMETER;
                    }
                    let address = map.address + offset;
                    self.spaces[index].map(at, Mapping { size, address });
                }
            }
            _ => return NOT_IMPLEMENTED,
        }
        0
    }

    fn control_command(&mut self, number: u32, a: &mut Arguments) -> u32 {
        const SLOT: u32 = 0xff;
        let (id, value) = (a.get(0), a.get(4));
        match number {
            0x14 => a.set(4, self.syncpoints.value(id)),
            0x15 => self.syncpoints.increment(id),
            0x16 | 0x19 if self.syncpoints.reached(id, value) => {
                if number == 0x19 {
                    a.set(12, self.syncpoints.value(id));
                }
            }
            0x16 | 0x19 => return TIMEOUT,
            0x1c => {
                if let Some(wait) = self.waits.get_mut((id & SLOT) as usize) {
                    wait.fence = None;
                }
            }
            0x1d | 0x1e => {
                if self.syncpoints.reached(id, value) {
                    a.set(12, self.syncpoints.value(id));
                    return 0;
                }
                if a.get(8) == 0 {
                    return TIMEOUT;
                }
                let slot = match number {
                    0x1d => self.waits.iter().position(|w| w.fence.is_none()),
                    _ => Some((a.get(12) & SLOT) as usize),
                };
                let Some(slot) = slot.filter(|&s| s < self.waits.len()) else { return BAD_PARAMETER };
                self.waits[slot].fence = Some((id, value));
                a.set(12, 1 << 28 | id << 16 | slot as u32);
                return TIMEOUT;
            }
            0x1f => {}
            0x20 | 0x21 => {
                if let Some(wait) = self.waits.get_mut((id & SLOT) as usize) {
                    wait.fence = None;
                }
            }
            0x1b => return NO_SETTING,
            _ => return NOT_IMPLEMENTED,
        }
        0
    }

    fn gpu_command(&mut self, number: u32, a: &mut Arguments) -> u32 {
        const DATA: usize = 16;
        match number {
            // The size of the context for coarse depth culling, and what it can do.
            1 => a.set(0, 1),
            2 => {
                for (i, v) in [0x20, 0x20, 0x400, 0x800, 0x20, 0x20, 0xc0, 0x20, 0x40, 0x10].into_iter().enumerate() {
                    a.set(i * 4, v);
                }
            }
            3 => {}
            5 => {
                a.set_u64(0, 0xa0);
                for (i, v) in CHARACTERISTICS.into_iter().enumerate() {
                    a.set(DATA + i * 4, v);
                }
            }
            // Two texture processors.
            6 => a.set(DATA, 3),
            0x14 => {
                a.set(0, 7);
                a.set(4, 1);
            }
            0x1c => a.set_u64(0, self.clock.ticks()),
            _ => return NOT_IMPLEMENTED,
        }
        0
    }

    fn channel_command(&mut self, index: usize, number: u32, a: &mut Arguments, memory: &mut Memory, entries: &[u8]) -> u32 {
        const FENCE: usize = 16;
        const INLINE_ENTRIES: usize = 24;
        let Some(channel) = &self.channels[index] else { return BAD_PARAMETER };
        let id = channel.syncpoint;
        match number {
            // Memory file, timeout, objects, culling, errors, priority and user data.
            1 | 3 | 9 | 0xb | 0xc | 0xd | 0x14 => {}
            0x16 | 0x17 => a.0.fill(0),
            0x18 | 0x1a => {
                a.set(12, id);
                a.set(16, self.syncpoints.targets[id as usize]);
            }
            8 | 0x1b => {
                let inline = a.0.get(INLINE_ENTRIES..).unwrap_or(&[]).to_vec();
                let entries = if number == 8 { &inline } else { entries };
                let count = a.get(8) as usize;
                let entries = entries.chunks_exact(8).take(count).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
                let status = self.submit(index, a.get(12), a.get(FENCE + 4), entries, memory);
                a.set(FENCE, id);
                a.set(FENCE + 4, self.syncpoints.targets[id as usize]);
                return status;
            }
            _ => return NOT_IMPLEMENTED,
        }
        0
    }

    fn submit(
        &mut self,
        index: usize,
        flags: u32,
        increments: u32,
        entries: impl Iterator<Item = u64>,
        memory: &mut Memory,
    ) -> u32 {
        const GET_FENCE: u32 = 1 << 1;
        const HAS_INCREMENTS: u32 = 1 << 8;
        let Some(submitter) = &mut self.channels[index] else { return BAD_PARAMETER };
        let Some(space) = submitter.space.map(|i| &self.spaces[i]) else { return BAD_PARAMETER };
        let id = submitter.syncpoint as usize;
        if flags & HAS_INCREMENTS != 0 {
            self.syncpoints.targets[id] = self.syncpoints.targets[id].wrapping_add(increments);
        }
        let mut bus = Bus { memory, space, syncpoints: &mut self.syncpoints, clock: &self.clock, renderer: &mut self.renderer };
        for entry in entries {
            submitter.channel.run(&mut bus, Entry::from(entry));
        }
        if flags & GET_FENCE != 0 {
            self.syncpoints.targets[id] = self.syncpoints.targets[id].wrapping_add(1);
            self.syncpoints.increment(id as u32);
        }
        0
    }

    /// Events whose fences were reached.
    fn finished(&mut self) -> Vec<Object> {
        let mut events = Vec::new();
        for wait in &mut self.waits {
            if wait.fence.is_some_and(|(id, value)| self.syncpoints.reached(id, value)) {
                wait.fence = None;
                events.extend(wait.event);
            }
        }
        events
    }
}

/// The GPU of the Tegra X1, in the driver's `nvioctl_gpu_characteristics`.
const CHARACTERISTICS: [u32; 40] = [
    0x120, 0xb, 0xa1, 1, // architecture, implementation, revision, processing clusters
    0x4_0000, 0, 0, 0, // cache and video memory sizes
    2, 0x20, 0x2_0000, 0x2_0000, // texture processors, bus, big page and compression page sizes
    0x1b, 0x3_0000, 1, 0x503, // address bits of a directory, big page sizes, cluster mask, shader model
    0x503, 0x80, 0x28, 0, // shader model again, warps, address bits
    0x55, 0, 0x902d, 0xb197, // flags, 2D and 3D classes
    0xb1c0, 0xb06f, 0xa140, 0xb0b5, // compute, channel, inline and copy classes
    1, 0, 2, 1, // frame buffer partitions and caches
    0, 1, 0x2_1d70, 0, // texture units, clusters, cache mask
    0x3230_6d67, 0x62, 0, 0, // the name "gm20b"
];

/// The structure an ioctl reads and writes.
struct Arguments(Vec<u8>);

impl Arguments {
    fn get(&self, at: usize) -> u32 {
        self.0.get(at..at + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
    }

    fn get_u64(&self, at: usize) -> u64 {
        self.get(at) as u64 | (self.get(at + 4) as u64) << 32
    }

    fn set(&mut self, at: usize, v: u32) {
        if let Some(b) = self.0.get_mut(at..at + 4) {
            b.copy_from_slice(&v.to_le_bytes());
        }
    }

    fn set_u64(&mut self, at: usize, v: u64) {
        self.set(at, v as u32);
        self.set(at + 4, (v >> 32) as u32);
    }
}

pub struct Driver;

impl Service for Driver {
    fn name(&self) -> &'static str {
        "nvdrv"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            0 => {
                let path = read(p, request.input(0), 0x100)?;
                let path = String::from_utf8_lossy(&path).trim_end_matches('\0').to_string();
                let fd = p.system.nv.open(&path);
                if fd.is_none() {
                    renegadelog::warn!(Gpu, "There is no device {path} yet");
                }
                reply.u32(fd.unwrap_or(0));
                reply.u32(if fd.is_some() { 0 } else { NO_DEVICE });
            }
            // The plain call, one with more input, and one with more output.
            1 | 11 | 12 => {
                let status = control(p, request)?;
                reply.u32(status);
            }
            2 => {
                let status = p.system.nv.close(request.u32(0));
                reply.u32(status);
            }
            3 | 8 => reply.u32(0),
            4 => {
                let event = event(p, request.u32(0), request.u32(4));
                reply.u32(if event.is_some() { 0 } else { BAD_PARAMETER });
                if let Some(event) = event {
                    reply.copy(event);
                }
            }
            13 => {}
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

fn event(p: &mut Process, fd: u32, number: u32) -> Option<Object> {
    let device = p.system.nv.device(fd)?;
    if let Some(&event) = p.system.nv.events.get(&(fd, number)) {
        return Some(event);
    }
    let event = p.new_event(false);
    if device == Device::Control {
        // Newer programs mark the format in which the slot has 8 bits.
        let slot = if number >> 28 & 1 != 0 { number & 0xff } else { number & 0xf };
        p.system.nv.waits.get_mut(slot as usize)?.event = Some(event);
    }
    p.system.nv.events.insert((fd, number), event);
    Some(event)
}

fn read(p: &Process, (at, size): (u64, u64), limit: u64) -> Result<Vec<u8>, u32> {
    let mut data = vec![0; size.min(limit) as usize];
    p.mem.read_bytes(at, &mut data).map_err(|_| result::INVALID_ADDRESS)?;
    Ok(data)
}

fn control(p: &mut Process, request: &Request) -> Result<u32, u32> {
    /// Where the data that newer calls return apart is in the structure.
    const APART: usize = 16;
    let (fd, code) = (request.u32(0), request.u32(4));
    let (to, out_size) = request.output(0);
    let mut data = read(p, request.input(0), MAX_ARGUMENTS)?;
    let more = if request.command == 11 { read(p, request.input(1), MAX_ARGUMENTS)? } else { Vec::new() };
    let (apart, apart_size) = if request.command == 12 { request.output(1) } else { (0, 0) };
    let wanted = out_size.min(MAX_ARGUMENTS) as usize;
    let apart_size = apart_size.min(MAX_ARGUMENTS) as usize;
    data.resize(data.len().max(wanted).max(APART + apart_size), 0);
    let mut arguments = Arguments(data);
    let number = code & 0xff;
    let nv = &mut p.system.nv;
    let device = nv.device(fd);
    let status = match device {
        Some(Device::Map) => nv.map_command(number, &mut arguments),
        Some(Device::Control) => nv.control_command(number, &mut arguments),
        Some(Device::GpuControl) => nv.gpu_command(number, &mut arguments),
        Some(Device::Space(i)) => {
            // Only what was sent counts as entries.
            arguments.0.truncate(request.input(0).1.max(out_size).min(MAX_ARGUMENTS) as usize);
            nv.space_command(i, number, &mut arguments)
        }
        Some(Device::Channel(i)) => nv.channel_command(i, number, &mut arguments, &mut p.mem, &more),
        None => BAD_PARAMETER,
    };
    match status {
        0 | TIMEOUT | NO_SETTING => {}
        NOT_IMPLEMENTED => renegadelog::warn!(Gpu, "{device:?} has no ioctl {code:#x} yet"),
        _ => renegadelog::warn!(Gpu, "ioctl {code:#x} of {device:?} failed with {status}"),
    }
    for event in p.system.nv.finished() {
        p.signal(Some(event));
    }
    p.mem.write_bytes(to, &arguments.0[..wanted]).map_err(|_| result::INVALID_ADDRESS)?;
    if apart_size != 0 {
        let data = &arguments.0[APART..APART + apart_size];
        p.mem.write_bytes(apart, data).map_err(|_| result::INVALID_ADDRESS)?;
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_space() {
        let mut space = Space::default();
        let at = space.find(0x3000, SMALL_PAGE, 0).unwrap();
        assert_eq!(at, SMALL_AREA.0);
        space.map(at, Mapping { size: 0x3000, address: 0x10_0000 });
        space.reserved.insert(at + 0x3000, 0x1000);
        assert_eq!(space.find(0x1000, SMALL_PAGE, 0), Some(at + 0x4000));
        assert_eq!(space.find(0x1000, SMALL_PAGE, 0x1_0000), Some(at + 0x1_0000));
        assert_eq!(space.find(0x1000, BIG_PAGE, 0), Some(BIG_AREA.0));

        // Replacing the middle splits what was there.
        space.map(at + 0x1000, Mapping { size: 0x1000, address: 0x20_0000 });
        let mut parts = Vec::new();
        assert!(space.walk(at + 0x800, 0x2000, |a, i, n| {
            parts.push((a, i, n));
            true
        }));
        assert_eq!(parts, [(0x10_0800, 0, 0x800), (0x20_0000, 0x800, 0x1000), (0x10_2000, 0x1800, 0x800)]);
        assert!(!space.walk(at + 0x2800, 0x1000, |_, _, _| true));
        space.unmap(at, 0x3000);
        assert!(space.mappings.is_empty());
    }

    #[test]
    fn syncpoints_wrap() {
        let mut s = Syncpoints::default();
        let id = s.allocate().unwrap();
        s.values[id as usize] = u32::MAX;
        assert!(!s.reached(id, 1));
        s.increment(id);
        s.increment(id);
        assert!(s.reached(id, 1) && s.reached(id, u32::MAX) && !s.reached(id, 2));
    }
}
