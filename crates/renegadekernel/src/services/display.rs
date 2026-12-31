// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/display.rs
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

//! `vi`: displays and layers, and the Android buffer queue that frames go through.

pub(crate) mod kept;

use std::collections::VecDeque;
use std::ops::Range;
use std::time::{Duration, Instant};

use renegademaxwell::buffer::Buffer;
use renegademaxwell::render::Image;
use renegademaxwell::tiling::Layout;

use super::gpu::{Drawn, Finished};
use super::pace::{self, Schedule, Turn};
use super::Simple;
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{Object, Process};

const SLOTS: usize = 64;
const DISPLAY: u64 = 1;
const LAYER: u64 = 1;
const BINDER: u32 = 1;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const FRAME_TIME: Duration = Duration::from_nanos(16_666_667);

const WOULD_BLOCK: i32 = -11;
const BAD_VALUE: i32 = -22;
const NO_INIT: i32 = -19;

const LAYOUT_BLOCK_LINEAR: u32 = 3;

/// A finished picture.
#[derive(Clone, Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// RGBA, 8 bits each, top row first. Empty if there is an image.
    pub pixels: Vec<u8>,
    /// What the GPU drew.
    pub image: Option<Shown>,
}

/// An image of the renderer, and how to show it.
#[derive(Clone)]
pub struct Shown {
    pub image: Image,
    /// The size that the program thinks the image has. It can have more or fewer pixels.
    pub size: [u32; 2],
    /// Left, top, width and height of the part to show, by that size.
    pub area: [u32; 4],
    /// Sideways and upside down.
    pub mirrored: [bool; 2],
}

impl Shown {
    /// The part to show of an image that really has this size.
    pub fn real_area(&self, real: [u32; 2]) -> [u32; 4] {
        let side = |v: u32, i: usize| (v as u64 * real[i] as u64 / self.size[i].max(1) as u64) as u32;
        let [x, y, w, h] = self.area;
        let (left, top) = (side(x, 0), side(y, 1));
        [left, top, (side(x + w, 0) - left).max(1), (side(y + h, 1) - top).max(1)]
    }
}

impl Frame {
    /// Replaces the image by its pixels, which hold all of it.
    pub fn fill(&mut self, pixels: Vec<u8>, [width, height]: [u32; 2]) {
        let Some(shown) = self.image.take() else { return };
        let [x, y, w, h] = shown.real_area([width, height]).map(|v| v as i32);
        self.pixels = pixels;
        (self.width, self.height) = cut(&mut self.pixels, (width, height), [x, y, x + w, y + h]);
        mirror(self, shown.mirrored);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum SlotState {
    #[default]
    Free,
    Dequeued,
    Queued,
    Shown,
}

#[derive(Clone, Copy, Default, Debug)]
struct Surface {
    width: u32,
    height: u32,
    format: u32,
    layout: u32,
    pitch: u32,
    nvmap: u32,
    offset: u32,
    block_height_log2: u32,
}

#[derive(Clone, Default)]
pub(super) struct Slot {
    pub state: SlotState,
    /// The flattened buffer as the client gave it, which it can ask for again.
    flattened: Vec<u8>,
    surface: Option<Surface>,
    crop: [i32; 4],
    /// How the program wants the picture turned.
    transform: u32,
}

/// The one screen, shared by every display service.
pub struct Display {
    pub(super) slots: Vec<Slot>,
    /// Slots that will be shown, and by what to ask the GPU for their pictures.
    pub(super) queued: VecDeque<(usize, Option<u64>)>,
    /// The screen was refreshed without the picture that waits, which was not finished.
    pub(super) is_late: bool,
    /// Signaled when a slot becomes free.
    free_event: Option<Object>,
    vsync_event: Option<Object>,
    next_vsync: Option<Instant>,
    pub frame: Frame,
    /// Counts the frames that were shown.
    pub shown: u64,
    /// Counts the frames of the program, also those that were left out.
    pub passed: u64,
    /// For how many refreshes of the screen each frame should stay.
    pub interval: u32,
    pub(super) schedule: Schedule,
}

impl Default for Display {
    fn default() -> Self {
        Display {
            slots: vec![Slot::default(); SLOTS],
            queued: VecDeque::new(),
            is_late: false,
            free_event: None,
            vsync_event: None,
            next_vsync: None,
            frame: Frame::default(),
            shown: 0,
            passed: 0,
            interval: 1,
            schedule: Schedule::default(),
        }
    }
}

impl Display {
    /// When a picture that comes now should be on the screen, after all that wait already.
    fn due_after_queued(&self) -> Option<Instant> {
        let refreshes = self.schedule.left() + self.queued.len() as i64 * self.interval as i64;
        let time = crate::speed::on_host(FRAME_TIME) * refreshes.unsigned_abs() as u32;
        self.next_vsync.and_then(|next| if refreshes < 0 { next.checked_sub(time) } else { next.checked_add(time) })
    }
}

/// The columns and rows of a surface that are shown. An empty crop shows everything.
fn shown_part((width, height): (usize, usize), crop: [i32; 4]) -> (Range<usize>, Range<usize>) {
    let [left, top, right, bottom] = crop.map(|v| v.max(0) as usize);
    let (xs, ys) = (left..right.min(width), top..bottom.min(height));
    if xs.is_empty() || ys.is_empty() { (0..width, 0..height) } else { (xs, ys) }
}

/// Keeps only the shown part of a picture, and returns its size.
fn cut(pixels: &mut Vec<u8>, (width, height): (u32, u32), crop: [i32; 4]) -> (u32, u32) {
    const BYTES: usize = 4;
    let width = width as usize;
    let (xs, ys) = shown_part((width, height as usize), crop);
    let row = xs.len() * BYTES;
    // Every row moves towards the start, so none is overwritten before it has moved.
    for (to, y) in ys.clone().enumerate() {
        let from = (y * width + xs.start) * BYTES;
        pixels.copy_within(from..from + row, to * row);
    }
    pixels.truncate(row * ys.len());
    (xs.len() as u32, ys.len() as u32)
}

/// Whether a transformation mirrors sideways and upside down.
fn mirrored(transform: u32) -> [bool; 2] {
    [transform & 1 != 0, transform & 2 != 0]
}

fn mirror(frame: &mut Frame, [sideways, upside_down]: [bool; 2]) {
    let row = frame.width as usize * 4;
    if upside_down && row > 0 {
        let half = frame.pixels.len() / row / 2 * row;
        let (top, rest) = frame.pixels.split_at_mut(half);
        for (a, b) in top.chunks_exact_mut(row).zip(rest.chunks_exact_mut(row).rev()) {
            a.swap_with_slice(b);
        }
    }
    if sideways && row > 0 {
        for line in frame.pixels.chunks_exact_mut(row) {
            let pixels = line.as_chunks_mut::<4>().0;
            pixels.reverse();
        }
    }
}

impl Process {
    /// When the screen refreshes next, once something uses it.
    pub(crate) fn next_vsync(&self) -> Option<Instant> {
        self.system.display.next_vsync
    }

    /// Refreshes the screen if it is time.
    pub(crate) fn refresh_screen(&mut self, now: Instant) {
        let display = &mut self.system.display;
        let Some(due) = display.next_vsync.filter(|&t| t <= now) else { return };
        // After a long stall there is no point in catching up.
        display.next_vsync = Some((due + crate::speed::on_host(FRAME_TIME)).max(now));
        display.schedule.refresh();
        let vsync = display.vsync_event;
        self.system.display.is_late = false;
        if !self.show_next() {
            self.take_turn();
        }
        self.signal(vsync);
        self.update_controllers();
    }

    /// Shows a picture that should have been on the screen already, now that it is finished.
    pub(crate) fn show_late(&mut self) {
        self.pass_left_out();
        if self.system.display.is_late && self.show_next() {
            self.system.display.is_late = false;
        }
    }

    /// The next picture was not drawn.
    fn leave_out(&mut self, slot: usize) {
        let display = &mut self.system.display;
        display.queued.pop_front();
        display.slots[slot].state = SlotState::Free;
        display.passed += 1;
        display.schedule.passed(display.interval, true);
    }

    /// Gives the program back what was not drawn, without waiting for the screen.
    fn pass_left_out(&mut self) {
        let mut is_any = false;
        while let Some(&(slot, Some(ticket))) = self.system.display.queued.front() {
            if !self.system.nv.gpu.is_left_out(ticket) {
                break;
            }
            self.leave_out(slot);
            is_any = true;
        }
        if is_any {
            self.tell_of_free_buffers();
        }
    }

    /// `false` if there is no other picture, or it is not finished or not its turn yet.
    fn show_next(&mut self) -> bool {
        self.pass_left_out();
        let Some(&(next, ticket)) = self.system.display.queued.front() else { return false };
        // The one on the screen stays as long as the program wants.
        if !self.system.display.schedule.is_due() {
            return false;
        }
        let drawn = match ticket {
            Some(ticket) => match self.system.nv.gpu.picture(ticket) {
                Some(Finished::Drawn(drawn)) => drawn,
                // It was finished just now.
                Some(Finished::LeftOut) => {
                    self.leave_out(next);
                    self.tell_of_free_buffers();
                    return self.show_next();
                }
                None => return false,
            },
            None => None,
        };
        let display = &mut self.system.display;
        display.queued.pop_front();
        display.passed += 1;
        let lost = display.schedule.passed(display.interval, pace::catches_up(display.interval));
        for slot in display.slots.iter_mut().filter(|s| s.state == SlotState::Shown) {
            slot.state = SlotState::Free;
        }
        display.slots[next].state = SlotState::Shown;
        let (surface, crop, transform) = (display.slots[next].surface, display.slots[next].crop, display.slots[next].transform);
        let old = std::mem::take(&mut display.frame);
        // The old picture stays if there is no new one.
        let (frame, new) = match surface {
            Some(s) => self.read_surface(s, drawn, crop, mirrored(transform), old),
            None => (old, false),
        };
        self.system.display.frame = frame;
        if new {
            self.system.display.shown += 1;
        }
        self.tell_of_free_buffers();
        if lost != 0 {
            self.lose_refreshes(lost);
        }
        true
    }

    /// Programs wait for this event before they ask for a buffer. If it stayed on while there is none, they would ask again and
    /// again, tens of thousands of times a second.
    pub(super) fn tell_of_free_buffers(&mut self) {
        let display = &self.system.display;
        let mut known = display.slots.iter().filter(|s| s.surface.is_some()).peekable();
        let is_free = known.peek().is_none() || known.any(|s| s.state == SlotState::Free);
        match display.free_event {
            Some(Object::Event(i)) if !is_free => self.events[i] = false,
            event => self.signal(event),
        }
    }

    pub(crate) fn signal(&mut self, event: Option<Object>) {
        if let Some(Object::Event(i)) = event {
            self.events[i] = true;
            self.notify(Object::Event(i));
        }
    }

    fn start_screen(&mut self) {
        self.system.display.next_vsync.get_or_insert_with(|| Instant::now() + crate::speed::on_host(FRAME_TIME));
        self.clock_changed = true;
    }

    /// Replaces a picture. `false` if the surface cannot be read, and the picture is as before.
    fn read_surface(&mut self, s: Surface, drawn: Drawn, crop: [i32; 4], mirrored: [bool; 2], mut frame: Frame) -> (Frame, bool) {
        // What the GPU drew is not in guest memory.
        if let Some((image, [width, height])) = drawn {
            let (xs, ys) = shown_part((width as usize, height as usize), crop);
            let area = [xs.start, ys.start, xs.len(), ys.len()].map(|v| v as u32);
            renegademaxwell::shown::set(area);
            frame.pixels.clear();
            (frame.width, frame.height, frame.image) = (area[2], area[3], Some(Shown { image, size: [width, height], area, mirrored }));
            return (frame, true);
        }
        let size = self.fill_frame(s, crop, &mut frame.pixels);
        if let Some((width, height)) = size {
            (frame.width, frame.height, frame.image) = (width, height, None);
            mirror(&mut frame, mirrored);
        }
        (frame, size.is_some())
    }

    fn fill_frame(&self, s: Surface, crop: [i32; 4], pixels: &mut Vec<u8>) -> Option<(u32, u32)> {
        const MAX_SIDE: u32 = 8192;
        let base = self.system.nv.address(s.nvmap)?.checked_add(s.offset as u64)?;
        if s.width == 0 || s.height == 0 || s.width > MAX_SIDE || s.height > MAX_SIDE || s.block_height_log2 > 5 {
            return None;
        }
        let bytes = if matches!(s.format, 4 | 7) { 2 } else { 4 };
        let (width, height) = (s.width as usize, s.height as usize);
        let row = width * bytes;
        let pitch = (s.pitch as usize).clamp(row, MAX_SIDE as usize * 8);
        let stride = row.next_multiple_of(64);
        let mut linear = Buffer::new(stride * height);
        if s.layout == LAYOUT_BLOCK_LINEAR {
            let layout = Layout::new(pitch, height, 1, s.block_height_log2, 0)?;
            let mut data = Buffer::new(layout.size());
            self.mem.read_bytes(base, &mut data).ok()?;
            for (y, line) in linear.chunks_exact_mut(stride).enumerate() {
                layout.read_line(&data, 0, 0, y, 0, &mut line[..row]);
            }
        } else {
            for y in 0..height {
                self.mem.read_bytes(base + (y * pitch) as u64, &mut linear[y * stride..y * stride + row]).ok()?;
            }
        }
        let (xs, ys) = shown_part((width, height), crop);
        pixels.clear();
        pixels.reserve(xs.len() * ys.len() * 4);
        for y in ys.clone() {
            let line = &linear[y * stride + xs.start * bytes..y * stride + xs.end * bytes];
            if matches!(s.format, 1 | 2) {
                // Already in the right order. Doing whole lines at once is much faster.
                let start = pixels.len();
                pixels.extend_from_slice(line);
                for p in pixels[start..].chunks_exact_mut(4) {
                    p[3] = 255;
                }
                continue;
            }
            for p in line.chunks_exact(bytes) {
                pixels.extend_from_slice(&to_rgba(p, s.format));
            }
        }
        Some((xs.len() as u32, ys.len() as u32))
    }
}

fn to_rgba(p: &[u8], format: u32) -> [u8; 4] {
    match format {
        // RGB565
        4 => {
            let v = u16::from_le_bytes([p[0], p[1]]);
            let (r, g, b) = ((v >> 11) as u8, (v >> 5 & 63) as u8, (v & 31) as u8);
            [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2, 255]
        }
        // RGBA4444
        7 => {
            let v = u16::from_le_bytes([p[0], p[1]]);
            [(v & 15) as u8 * 17, (v >> 4 & 15) as u8 * 17, (v >> 8 & 15) as u8 * 17, 255]
        }
        // BGRA
        5 => [p[2], p[1], p[0], 255],
        _ => [p[0], p[1], p[2], 255],
    }
}

pub fn root(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0..=2 => reply.service(Simple { name: "vi application", run: application }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Writes the parcel that names the layer's buffer queue.
fn native_window(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    let mut parcel = Parcel::default();
    for v in [2, 0, BINDER, 0, 0, 0] {
        parcel.u32(v);
    }
    parcel.data.extend_from_slice(b"dispdrv\0");
    parcel.u32(0);
    parcel.u32(0);
    let bytes = parcel.finish(&[0; 4]);
    p.mem.write_bytes(request.output(0).0, &bytes).map_err(|_| result::INVALID_ADDRESS)?;
    reply.u64(bytes.len() as u64);
    p.start_screen();
    Ok(())
}

fn application(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        100 | 103 => reply.service(Binder),
        101 => reply.service(Simple { name: "vi system", run: system }),
        102 => reply.service(Simple { name: "vi manager", run: manager }),
        1010 | 1011 => reply.u64(DISPLAY),
        1020 | 1101 | 2021 | 2031 | 2101 => {}
        1102 => {
            reply.u64(WIDTH as u64);
            reply.u64(HEIGHT as u64);
        }
        2020 => native_window(p, request, reply)?,
        2030 => {
            reply.u64(LAYER);
            native_window(p, request, reply)?;
        }
        5202 => {
            p.start_screen();
            let event = p.system.display.vsync_event.unwrap_or_else(|| p.new_event(false));
            p.system.display.vsync_event = Some(event);
            reply.copy(event);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn system(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        1200 => reply.u64(0),
        1202 => reply.u64(100),
        1203 => {
            reply.u32(WIDTH);
            reply.u32(HEIGHT);
        }
        2201 | 2203 | 2205 | 2207 | 2209 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn manager(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        2010 => reply.u64(LAYER),
        2011 | 4201 | 4203 | 4205 | 6000 | 6001 | 7000 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

#[derive(Default)]
struct Parcel {
    data: Vec<u8>,
}

impl Parcel {
    fn u32(&mut self, v: u32) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }

    /// Adds the header, which has the size and offset of the data and of the objects.
    fn finish(self, objects: &[u8]) -> Vec<u8> {
        const HEADER: u32 = 16;
        let size = self.data.len() as u32;
        let mut out = Vec::new();
        for v in [size, HEADER, objects.len() as u32, HEADER + size] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.data);
        out.extend_from_slice(objects);
        out
    }
}

/// Reads a parcel. Past the end everything is zero.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// Starts after the header and the interface name.
    fn new(parcel: &'a [u8]) -> Reader<'a> {
        let offset = parcel.get(4..8).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
        let mut r = Reader { data: parcel.get(offset..).unwrap_or(&[]), at: 4 };
        let characters = r.u32() as usize;
        r.at = r.at.saturating_add(characters.saturating_add(1).saturating_mul(2)).saturating_add(3) & !3;
        r
    }

    fn u32(&mut self) -> u32 {
        let v = self.bytes(4).try_into().map_or(0, u32::from_le_bytes);
        self.at = self.at.saturating_add(4);
        v
    }

    fn bytes(&self, n: usize) -> &'a [u8] {
        self.at.checked_add(n).and_then(|end| self.data.get(self.at..end)).unwrap_or(&[])
    }

    fn flattened(&mut self) -> Vec<u8> {
        let size = self.u32() as usize;
        self.u32();
        let bytes = self.bytes(size).to_vec();
        self.at = self.at.saturating_add(size);
        bytes
    }
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}

fn surface(flattened: &[u8]) -> Option<Surface> {
    const NV_MAGIC: u32 = 0xdaff_caff;
    const FIRST_PLANE: usize = 10;
    let words = words(flattened);
    let magic = words.iter().position(|&w| w == NV_MAGIC)?;
    let plane = words.get(magic + FIRST_PLANE..magic + FIRST_PLANE + 10)?;
    Some(Surface {
        width: plane[0],
        height: plane[1],
        format: *words.get(4)?,
        layout: plane[4],
        pitch: plane[5],
        nvmap: words[magic.checked_sub(2)?],
        offset: plane[7],
        block_height_log2: plane[9],
    })
}

struct Binder;

impl Service for Binder {
    fn name(&self) -> &'static str {
        "vi binder"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        match request.command {
            0 | 3 => {
                const MAX_PARCEL: u64 = 0x10000;
                let (at, size) = request.input(0);
                let mut parcel = vec![0; size.min(MAX_PARCEL) as usize];
                p.mem.read_bytes(at, &mut parcel).map_err(|_| result::INVALID_ADDRESS)?;
                let answer = transact(p, request.u32(4), Reader::new(&parcel)).finish(&[]);
                p.take_turn();
                p.tell_of_free_buffers();
                let (at, size) = request.output(0);
                let size = answer.len().min(size as usize);
                p.mem.write_bytes(at, &answer[..size]).map_err(|_| result::INVALID_ADDRESS)?;
            }
            1 => {}
            2 => {
                let event = p.system.display.free_event.unwrap_or_else(|| p.new_event(true));
                p.system.display.free_event = Some(event);
                p.tell_of_free_buffers();
                reply.copy(event);
            }
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

fn transact(p: &mut Process, code: u32, mut input: Reader) -> Parcel {
    const REQUEST_BUFFER: u32 = 1;
    const SET_BUFFER_COUNT: u32 = 2;
    const DEQUEUE: u32 = 3;
    const DETACH: u32 = 4;
    const QUEUE: u32 = 7;
    const CANCEL: u32 = 8;
    const QUERY: u32 = 9;
    const CONNECT: u32 = 10;
    const DISCONNECT: u32 = 11;
    const SET_PREALLOCATED: u32 = 14;

    let display = &mut p.system.display;
    let mut out = Parcel::default();
    let status = |out: &mut Parcel, v: i32| out.u32(v as u32);
    // Size, rotation and how many frames wait.
    let screen = |out: &mut Parcel, waiting: usize| {
        for v in [WIDTH, HEIGHT, 0, waiting as u32] {
            out.u32(v);
        }
    };
    match code {
        REQUEST_BUFFER => match display.slots.get(input.u32() as usize).filter(|s| !s.flattened.is_empty()) {
            Some(slot) => {
                out.u32(1);
                out.u32(slot.flattened.len() as u32);
                out.u32(0);
                out.data.extend_from_slice(&slot.flattened);
                status(&mut out, 0);
            }
            None => {
                out.u32(0);
                status(&mut out, BAD_VALUE);
            }
        },
        SET_BUFFER_COUNT => status(&mut out, 0),
        DEQUEUE => {
            let any = display.slots.iter().any(|s| s.surface.is_some());
            let free = display.slots.iter().position(|s| s.surface.is_some() && s.state == SlotState::Free);
            if let Some(i) = free {
                display.slots[i].state = SlotState::Dequeued;
            }
            out.u32(free.map_or(u32::MAX, |i| i as u32));
            // A fence that is already done: its size, no descriptors, and no entries.
            out.u32(1);
            out.u32(0x24);
            for _ in 0..10 {
                out.u32(0);
            }
            status(&mut out, if free.is_some() { 0 } else if any { WOULD_BLOCK } else { NO_INIT });
        }
        QUEUE => {
            let i = input.u32() as usize;
            let info = words(&input.flattened());
            let known = display.slots.get_mut(i).filter(|s| s.surface.is_some() && s.state == SlotState::Dequeued);
            let ok = known.is_some();
            if let Some(slot) = known {
                // The crop follows a 64-bit time and a flag.
                slot.crop = std::array::from_fn(|k| info.get(3 + k).map_or(0, |&v| v as i32));
                slot.transform = info.get(8).copied().unwrap_or(0);
                slot.state = SlotState::Queued;
                display.interval = info.get(11).copied().unwrap_or(1).clamp(1, 4);
                let at = slot.surface.and_then(|s| p.system.nv.address(s.nvmap)?.checked_add(s.offset as u64));
                let turn = Turn { due: display.due_after_queued(), interval: display.interval };
                // The GPU gets to this after everything that the program had it draw before.
                let ticket = at.and_then(|at| p.system.nv.gpu.show(at, turn));
                display.queued.push_back((i, ticket));
            }
            screen(&mut out, display.queued.len());
            status(&mut out, if ok { 0 } else { BAD_VALUE });
        }
        CANCEL | DETACH => {
            if let Some(slot) = display.slots.get_mut(input.u32() as usize) {
                slot.state = SlotState::Free;
                if code == DETACH {
                    *slot = Slot::default();
                }
            }
            status(&mut out, 0);
        }
        QUERY => {
            let v = match input.u32() {
                0 => WIDTH,
                1 => HEIGHT,
                // The format, then the least number of buffers the screen holds on to.
                2 => 1,
                3 => 1,
                _ => 0,
            };
            out.u32(v);
            status(&mut out, 0);
        }
        CONNECT => {
            screen(&mut out, 0);
            status(&mut out, 0);
        }
        DISCONNECT => {
            display.slots.fill(Slot::default());
            display.queued.clear();
            status(&mut out, 0);
        }
        SET_PREALLOCATED => {
            let i = input.u32() as usize;
            let flattened = if input.u32() != 0 { input.flattened() } else { Vec::new() };
            if let Some(slot) = display.slots.get_mut(i) {
                *slot = Slot { surface: surface(&flattened), flattened, ..Slot::default() };
            }
            display.queued.retain(|q| q.0 != i);
            status(&mut out, 0);
        }
        _ => {
            renegadelog::warn!(Display, "The buffer queue has no transaction {code} yet");
            status(&mut out, BAD_VALUE);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_cut_to_the_shown_part() {
        let picture: Vec<u8> = (0..12).flat_map(|i| [i; 4]).collect();
        let mut pixels = picture.clone();
        assert_eq!(cut(&mut pixels, (4, 3), [1, 1, 3, 9]), (2, 2));
        assert_eq!(pixels, [5, 6, 9, 10].iter().flat_map(|&i| [i; 4]).collect::<Vec<u8>>());
        pixels.clone_from(&picture);
        assert_eq!(cut(&mut pixels, (4, 3), [0; 4]), (4, 3));
        assert_eq!(pixels, picture);
    }
}
