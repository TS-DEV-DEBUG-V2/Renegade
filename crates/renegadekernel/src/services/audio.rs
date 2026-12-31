// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/audio.rs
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

//! Sound: the simple outputs that programs fill themselves, and the audio renderer, which plays and mixes voices.
//! Effects and splitters have files of their own.

pub(crate) mod kept;
mod stretch;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use renegadecpu::mem::Memory;

use self::stretch::{Holds, Stretch};
use super::effects::{self, Effect};
use super::splitter::Splitters;
use super::Simple;
use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::{Object, Process};

/// Takes sound as pairs of samples for left and right.
pub type Speaker = Box<dyn FnMut(&[i16])>;

/// Samples each second, and how many there are in each step.
pub const RATE: u32 = 48000;
const STEP: usize = 240;
const STEP_TIME: Duration = Duration::from_millis(5);
/// After a stall longer than this the sound that was missed is left out.
const MOST_LATE: Duration = Duration::from_millis(100);

pub(super) const CHANNELS: usize = 6;
pub(super) const MIX_BUFFERS: usize = 24;
const WAVES: usize = 4;
const STARTED: u32 = 0;
const STOPPED: u32 = 1;
const PCM16: u8 = 2;
const PCM32: u8 = 4;
const PCM_FLOAT: u8 = 5;
const ADPCM: u8 = 6;
const NAME_SIZE: usize = 0x100;

const INVALID_RATE: u32 = 153 | 3 << 9;
const TOO_MANY_BUFFERS: u32 = 153 | 8 << 9;
const INVALID_ARGUMENT: u32 = 153 | 41 << 9;

type Frame<const N: usize> = [f32; N];

#[derive(Default)]
pub struct Audio {
    pub speaker: Option<Speaker>,
    next: Option<Instant>,
    stretch: Stretch,
    outputs: Vec<Weak<RefCell<Output>>>,
    renderers: Vec<Weak<RefCell<Renderer>>>,
}

impl Process {
    /// When the next piece of sound is due, once something makes any.
    pub(crate) fn next_sound(&self) -> Option<Instant> {
        self.system.audio.next
    }

    /// Makes the sound that is due.
    pub(crate) fn play_sound(&mut self, now: Instant) {
        while let Some(due) = self.system.audio.next.filter(|&t| t <= now) {
            let late = now - due > MOST_LATE;
            let next = if late { now } else { due } + STEP_TIME;
            let audio = &mut self.system.audio;
            audio.outputs.retain(|o| o.strong_count() != 0);
            audio.renderers.retain(|r| r.strong_count() != 0);
            audio.next = (!audio.outputs.is_empty() || !audio.renderers.is_empty()).then_some(next);
            let mut sum = [[0.0; 2]; STEP];
            let mut add = |sound: Vec<Frame<2>>| {
                for (sum, sound) in sum.iter_mut().zip(sound) {
                    *sum = [sum[0] + sound[0], sum[1] + sound[1]];
                }
            };
            let mut events = Vec::new();
            for output in audio.outputs.iter().filter_map(Weak::upgrade) {
                let mut output = output.borrow_mut();
                let before = output.released.len();
                add(output.play(&self.mem));
                if output.released.len() != before {
                    events.push(output.event);
                }
            }
            for renderer in audio.renderers.iter().filter_map(Weak::upgrade) {
                let mut renderer = renderer.borrow_mut();
                if renderer.started {
                    add(renderer.play(&self.mem));
                    events.push(renderer.event);
                }
            }
            let (sum, added) = audio.stretch.add(&sum);
            // The next step waits for as long as what was added plays.
            let wait = Duration::from_secs(1) * added as u32 / RATE;
            audio.next = audio.next.map(|next| next + wait);
            if let Some(speaker) = &mut audio.speaker {
                let samples: Vec<i16> = sum.as_flattened().iter().map(|&s| s as i16).collect();
                speaker(&samples);
            }
            for event in events {
                self.signal(Some(event));
            }
        }
    }

    /// So many refreshes of the screen will never get a picture, because the program was late.
    pub(crate) fn lose_refreshes(&mut self, count: u64) {
        const SAMPLES: usize = RATE as usize / 60;
        let audio = &mut self.system.audio;
        if audio.renderers.iter().filter_map(Weak::upgrade).any(|r| r.borrow().holds.seen) {
            audio.stretch.lose(count, SAMPLES);
        }
    }

    fn start_sound(&mut self) {
        if self.system.audio.next.is_none() {
            let where_to = if self.system.audio.speaker.is_some() { "" } else { ", which nobody hears" };
            renegadelog::info!(Sound, "The program makes sound at {RATE} Hz{where_to}");
        }
        self.system.audio.next.get_or_insert_with(|| Instant::now() + STEP_TIME);
        self.clock_changed = true;
    }
}

/// Changes the speed of sound by drawing lines between samples.
#[derive(Clone)]
struct Resampler<const N: usize> {
    last: [Frame<N>; 2],
    /// How far it is from the first of these to the second.
    at: f64,
}

impl<const N: usize> Default for Resampler<N> {
    fn default() -> Self {
        Resampler { last: [[0.0; N]; 2], at: 0.0 }
    }
}

impl<const N: usize> Resampler<N> {
    /// `speed` is how many samples go into each one that comes out. `pull` adds as many as it is asked for.
    fn run(&mut self, speed: f64, count: usize, pull: impl FnOnce(usize, &mut Vec<Frame<N>>)) -> Vec<Frame<N>> {
        const FASTEST: f64 = 64.0;
        let speed = if speed.is_finite() { speed.clamp(0.0, FASTEST) } else { 0.0 };
        let end = self.at + speed * count as f64;
        let needed = end as usize;
        let mut from = self.last.to_vec();
        pull(needed, &mut from);
        from.resize(needed + 2, [0.0; N]);
        let out = (0..count).map(|i| {
            let at = self.at + speed * i as f64;
            let (i, part) = (at as usize, at.fract() as f32);
            std::array::from_fn(|c| from[i][c] + (from[i + 1][c] - from[i][c]) * part)
        });
        let out = out.collect();
        self.last = [from[needed], from[needed + 1]];
        self.at = end - needed as f64;
        out
    }
}

/// Six channels are front left and right, center, low, and back left and right.
fn to_stereo(channels: &[f32]) -> Frame<2> {
    const SIDE: f32 = 0.707;
    match *channels {
        [] => [0.0; 2],
        [one] => [one; 2],
        [left, right, center, _, back_left, back_right, ..] => {
            [left + SIDE * (center + back_left), right + SIDE * (center + back_right)]
        }
        [left, right, ..] => [left, right],
    }
}

fn loud(v: f32) -> f32 {
    v.clamp(-32768.0, 32767.0)
}

/// Samples with 16 bits that follow each other. What cannot be read is silent.
fn read_samples(mem: &Memory, at: u64, count: usize) -> Vec<i16> {
    let mut bytes = vec![0; count * 2];
    if mem.read_bytes(at, &mut bytes).is_err() {
        bytes.fill(0);
    }
    bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
}

#[derive(Clone)]
struct Queued {
    /// How the program calls it.
    tag: u64,
    at: u64,
    frames: usize,
    played: usize,
}

#[derive(Clone)]
struct Output {
    rate: u32,
    channels: usize,
    state: u32,
    volume: f32,
    event: Object,
    queued: VecDeque<Queued>,
    released: VecDeque<u64>,
    played: u64,
    resampler: Resampler<2>,
}

impl Output {
    const MOST_QUEUED: usize = 32;

    fn play(&mut self, mem: &Memory) -> Vec<Frame<2>> {
        if self.state != STARTED {
            return Vec::new();
        }
        let Output { channels, queued, released, played, volume, .. } = self;
        let pull = |count: usize, out: &mut Vec<Frame<2>>| {
            let end = out.len() + count;
            while let Some(buffer) = queued.front_mut().filter(|_| out.len() < end) {
                let count = (buffer.frames - buffer.played).min(end - out.len());
                let at = buffer.at.wrapping_add((buffer.played * *channels * 2) as u64);
                for frame in read_samples(mem, at, count * *channels).chunks_exact(*channels) {
                    let mut wide = [0.0; CHANNELS];
                    wide.iter_mut().zip(frame).for_each(|(w, &s)| *w = s as f32 * *volume);
                    out.push(to_stereo(&wide[..*channels]).map(loud));
                }
                buffer.played += count;
                *played += count as u64;
                if buffer.played == buffer.frames {
                    released.push_back(buffer.tag);
                    queued.pop_front();
                }
            }
        };
        self.resampler.run(self.rate as f64 / RATE as f64, STEP, pull)
    }
}

/// Bytes that a program sent, which read as zero past the end.
pub(super) struct Bytes<'a>(pub(super) &'a [u8]);

impl Bytes<'_> {
    pub(super) fn get<const N: usize>(&self, at: usize) -> [u8; N] {
        self.0.get(at..at + N).map_or([0; N], |b| b.try_into().unwrap())
    }

    pub(super) fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.get(at))
    }

    pub(super) fn u64(&self, at: usize) -> u64 {
        u64::from_le_bytes(self.get(at))
    }

    pub(super) fn i16(&self, at: usize) -> i16 {
        i16::from_le_bytes(self.get(at))
    }

    pub(super) fn f32(&self, at: usize) -> f32 {
        let v = f32::from_le_bytes(self.get(at));
        if v.is_finite() { v } else { 0.0 }
    }

    pub(super) fn u8(&self, at: usize) -> u8 {
        self.get::<1>(at)[0]
    }

    fn part(&self, at: usize, size: usize) -> Bytes<'_> {
        Bytes(self.0.get(at..at + size).unwrap_or(&[]))
    }
}

/// A piece of sound that a voice plays.
#[derive(Clone, Copy, Default)]
struct Wave {
    at: u64,
    start: usize,
    end: usize,
    repeats: bool,
    ends_stream: bool,
    /// Where the state of the decoder is at its start, or 0.
    context: u64,
    waiting: bool,
}

#[derive(Clone, Copy, Default)]
struct Filter {
    /// Three factors for what goes in, and two for what came out.
    factors: [f32; 5],
    on: bool,
}

#[derive(Clone, Default)]
struct Voice {
    used: bool,
    state: u8,
    format: u8,
    speed: f64,
    channels: usize,
    volume: f32,
    filters: [Filter; 2],
    /// The two samples before, going in and out, for each filter and channel.
    filtered: [[[f32; 4]; CHANNELS]; 2],
    parameters: u64,
    mix: u32,
    splitter: u32,
    channel_ids: [u32; CHANNELS],
    waves: [Wave; WAVES],
    /// The wave that plays, and how much of it has.
    current: usize,
    done: usize,
    /// The program knows that this wave plays.
    is_seen: bool,
    consumed: u32,
    played: u64,
    /// The last samples that were decoded, newest first.
    history: [i32; 2],
    resampler: Resampler<CHANNELS>,
    /// How loud each channel was in each mix buffer, or nothing at the start.
    gains: Option<Box<[[f32; MIX_BUFFERS]; CHANNELS]>>,
    /// The same for each way of its splitter, but as they were given.
    ways: Vec<[f32; MIX_BUFFERS]>,
}

impl Voice {
    fn update(&mut self, v: Bytes) {
        if v.u8(8) != 0 {
            *self = Voice::default();
        }
        self.used = v.u8(9) != 0;
        (self.state, self.format) = (v.u8(10), v.u8(11));
        self.speed = v.u32(12) as f64 * v.f32(28) as f64;
        self.channels = (v.u32(24) as usize).min(CHANNELS);
        self.volume = v.f32(32);
        for (i, filter) in self.filters.iter_mut().enumerate() {
            let at = 36 + i * 12;
            *filter = Filter {
                factors: std::array::from_fn(|f| v.i16(at + 2 + f * 2) as f32 / 16384.0),
                on: v.u8(at) != 0,
            };
        }
        self.parameters = v.u64(72);
        self.mix = v.u32(88);
        self.splitter = v.u32(92);
        for (i, wave) in self.waves.iter_mut().enumerate() {
            let w = v.part(96 + i * 56, 56);
            // Those that were sent before may have played already.
            if w.u8(26) == 0 && w.u64(0) != 0 {
                *wave = Wave {
                    at: w.u64(0),
                    start: w.u32(16) as usize,
                    end: w.u32(20) as usize,
                    repeats: w.u8(24) != 0,
                    ends_stream: w.u8(25) != 0,
                    context: w.u64(32),
                    waiting: true,
                };
            }
        }
        self.channel_ids = std::array::from_fn(|i| v.u32(320 + i * 4));
        if self.state as u32 == STOPPED {
            while self.waves[self.current].waiting {
                self.finish_wave();
            }
            self.played = 0;
        }
    }

    fn finish_wave(&mut self) {
        let wave = &mut self.waves[self.current];
        wave.waiting = false;
        if wave.ends_stream {
            self.played = 0;
        }
        self.current = (self.current + 1) % WAVES;
        (self.done, self.is_seen) = (0, false);
        self.consumed = self.consumed.wrapping_add(1);
    }

    /// Adds samples of the waves that wait, and silence after them.
    fn pull(&mut self, mem: &Memory, count: usize, out: &mut Vec<Frame<CHANNELS>>) {
        let end = out.len() + count;
        while out.len() < end && self.waves[self.current].waiting {
            let wave = self.waves[self.current];
            let length = wave.end.saturating_sub(wave.start);
            let count = length.saturating_sub(self.done).min(end - out.len());
            self.decode(mem, wave, count, out);
            self.done += count;
            self.played += count as u64;
            if self.done >= length {
                let is_last = !self.waves[(self.current + 1) % WAVES].waiting;
                if wave.repeats && length != 0 {
                    self.done = 0;
                } else if is_last && !self.is_seen {
                    // Only silence would follow. A program that was late may wait to see this wave play, and would
                    // wait forever if it was gone already.
                    break;
                } else {
                    self.finish_wave();
                }
            }
        }
        out.resize(end, [0.0; CHANNELS]);
    }

    fn decode(&mut self, mem: &Memory, wave: Wave, count: usize, out: &mut Vec<Frame<CHANNELS>>) {
        let first = wave.start + self.done;
        if self.format == ADPCM {
            return self.decode_adpcm(mem, wave, first, count, out);
        }
        let size = match self.format {
            PCM16 => 2,
            PCM32 | PCM_FLOAT => 4,
            _ => 0,
        };
        let frame = size * self.channels;
        let mut bytes = vec![0; count * frame];
        if frame == 0 || mem.read_bytes(wave.at.wrapping_add((first * frame) as u64), &mut bytes).is_err() {
            out.resize(out.len() + count, [0.0; CHANNELS]);
            return;
        }
        for frame in bytes.chunks_exact(frame) {
            let mut samples = [0.0; CHANNELS];
            for (sample, b) in samples.iter_mut().zip(frame.chunks_exact(size)) {
                *sample = match self.format {
                    PCM16 => i16::from_le_bytes([b[0], b[1]]) as f32,
                    PCM32 => (i32::from_le_bytes(b.try_into().unwrap()) >> 16) as f32,
                    _ => Bytes(b).f32(0) * 32768.0,
                };
            }
            out.push(samples);
        }
    }

    /// 14 samples in 8 bytes, each a correction to what the two before it predict. Always one channel.
    fn decode_adpcm(&mut self, mem: &Memory, wave: Wave, first: usize, count: usize, out: &mut Vec<Frame<CHANNELS>>) {
        const SAMPLES: usize = 14;
        const BYTES: usize = 8;
        if self.done == 0 && wave.context != 0 {
            let context = read_samples(mem, wave.context, 3);
            self.history = [context[1] as i32, context[2] as i32];
        }
        let factors = read_samples(mem, self.parameters, 16);
        let block = first / SAMPLES;
        let mut bytes = vec![0; ((first + count).div_ceil(SAMPLES) - block) * BYTES];
        // The last block may be cut short, so they are read one by one.
        for (i, bytes) in bytes.chunks_exact_mut(BYTES).enumerate() {
            let at = wave.at.wrapping_add(((block + i) * BYTES) as u64);
            if mem.read_bytes(at, bytes).is_err() {
                bytes.fill(0);
            }
        }
        for i in first - block * SAMPLES..first - block * SAMPLES + count {
            let block = &bytes[i / SAMPLES * BYTES..][..BYTES];
            let place = i % SAMPLES;
            let packed = block[1 + place / 2];
            let digit = if place % 2 == 0 { packed as i8 >> 4 } else { (packed << 4) as i8 >> 4 } as i32;
            let pair = (block[0] >> 4 & 7) as usize * 2;
            let [one, two] = self.history;
            let guess = factors[pair] as i32 * one + factors[pair + 1] as i32 * two;
            let correction = (digit << (block[0] & 15)) << 11;
            let sample = (correction.saturating_add(guess).saturating_add(1024) >> 11).clamp(-32768, 32767);
            self.history = [sample, one];
            let mut frame = [0.0; CHANNELS];
            frame[0] = sample as f32;
            out.push(frame);
        }
    }

    fn play(&mut self, mem: &Memory, rate: u32, count: usize) -> Vec<Frame<CHANNELS>> {
        let mut resampler = std::mem::take(&mut self.resampler);
        let mut out = resampler.run(self.speed / rate as f64, count, |n, out| self.pull(mem, n, out));
        self.resampler = resampler;
        for (filter, before) in self.filters.iter().zip(&mut self.filtered).filter(|(f, _)| f.on) {
            let [b0, b1, b2, a1, a2] = filter.factors;
            for frame in &mut out {
                for (sample, [x1, x2, y1, y2]) in frame.iter_mut().zip(before.iter_mut()) {
                    let y = loud(b0 * *sample + b1 * *x1 + b2 * *x2 + a1 * *y1 + a2 * *y2);
                    (*x2, *x1, *y2, *y1) = (*x1, *sample, *y1, y);
                    *sample = y;
                }
            }
        }
        out
    }
}

#[derive(Clone)]
struct Mix {
    used: bool,
    id: u32,
    buffers: usize,
    volume: f32,
    into: u32,
    splitter: u32,
    gains: Vec<[f32; MIX_BUFFERS]>,
}

/// Adds one channel of a sound to a buffer, while its volume changes.
fn add_channel(out: &mut [f32], sound: &[Frame<CHANNELS>], channel: usize, from: f32, to: f32) {
    if from == 0.0 && to == 0.0 {
        return;
    }
    let slope = (to - from) / out.len() as f32;
    for (i, (out, frame)) in out.iter_mut().zip(sound).enumerate() {
        *out += frame[channel] * (from + slope * i as f32);
    }
}

#[derive(Clone, Default)]
struct Sink {
    inputs: Vec<u8>,
}

#[derive(Clone)]
struct Renderer {
    rate: u32,
    samples: usize,
    mix_buffers: u32,
    voice_count: usize,
    mix_count: usize,
    sink_count: usize,
    effect_count: usize,
    started: bool,
    event: Object,
    limit: u32,
    steps: u64,
    holds: Holds,
    voices: Vec<Voice>,
    /// How loud a channel of a voice is in each mix buffer.
    channels: Vec<[f32; MIX_BUFFERS]>,
    mixes: Vec<Mix>,
    sinks: Vec<Sink>,
    splitters: Splitters,
    effects: Vec<Effect>,
    resampler: Resampler<2>,
}

impl Renderer {
    fn new(request: &Request, event: Object) -> Result<Renderer, u32> {
        let counts = [8, 12, 16, 20, 24].map(|at| request.u32(at) as usize);
        let [_, submixes, voices, sinks, effects] = counts;
        if voices > 1024 || submixes > 256 || sinks > 256 || effects > 1024 {
            return Err(INVALID_ARGUMENT);
        }
        let (rate, samples) = (request.u32(0), request.u32(4));
        if !matches!((rate, samples), (32000, 160) | (48000, 240)) {
            return Err(INVALID_RATE);
        }
        Ok(Renderer {
            rate,
            samples: samples as usize,
            mix_buffers: request.u32(8),
            voice_count: voices,
            mix_count: submixes + 1,
            sink_count: sinks,
            effect_count: effects,
            started: false,
            event,
            limit: 100,
            steps: 0,
            holds: Holds::default(),
            voices: vec![Voice::default(); voices],
            channels: vec![[0.0; MIX_BUFFERS]; voices],
            mixes: Vec::new(),
            sinks: Vec::new(),
            splitters: Splitters::default(),
            effects: vec![Effect::default(); effects],
            resampler: Resampler::default(),
        })
    }

    /// Takes the wishes of the program, and answers with how things are.
    fn update(&mut self, bytes: &[u8]) -> Vec<u8> {
        const HEADER: usize = 64;
        const POOL: usize = 32;
        const CHANNEL: usize = 0x70;
        const IS_USED: usize = 100;
        const VOICE: usize = 0x170;
        const MIX: usize = 0x930;
        const SINK: usize = 0x140;
        let v = Bytes(bytes);
        let revision = (v.u32(0) >> 24).saturating_sub(b'0' as u32);
        let [behavior, pools, voices, channels, effects, mixes, sinks, performance] =
            std::array::from_fn(|i| v.u32(4 + i * 4) as usize);
        let total = v.u32(HEADER - 4) as usize;
        let mut at = HEADER + behavior;
        let pools_at = at;
        at += pools;
        for i in 0..(channels / CHANNEL).min(self.voice_count) {
            let c = v.part(at + i * CHANNEL, CHANNEL);
            // Those that nobody uses all say that they are the first one.
            if let Some(channel) = self.channels.get_mut(c.u32(0) as usize).filter(|_| c.u8(IS_USED) != 0) {
                *channel = std::array::from_fn(|m| c.f32(4 + m * 4));
            }
        }
        at += channels;
        for (i, voice) in self.voices.iter_mut().enumerate().take(voices / VOICE) {
            let before = voice.state;
            voice.update(v.part(at + i * VOICE, VOICE));
            self.holds.note(before, voice.state, self.steps);
        }
        at += voices;
        for (i, effect) in self.effects.iter_mut().enumerate().take(effects / effects::SIZE) {
            effect.update(v.part(at + i * effects::SIZE, effects::SIZE));
        }
        at += effects;
        // Splitters are in between, but only the total tells how large they are.
        let known = HEADER + behavior + pools + channels + voices + effects + mixes + sinks + performance;
        let splitters = total.saturating_sub(known);
        self.splitters.update(v.part(at, splitters), splitters);
        at += splitters;
        // Later versions only send the mixes that changed, with their number in front.
        const COUNT: usize = 32;
        let only_changed = mixes % MIX == COUNT;
        if !only_changed {
            self.mixes.clear();
        }
        let (first, count) = if only_changed { (at + COUNT, v.u32(at + 4) as usize) } else { (at, mixes / MIX) };
        for i in 0..count.min(mixes / MIX).min(self.mix_count) {
            let m = v.part(first + i * MIX, MIX);
            let mix = Mix {
                used: m.u8(12) != 0,
                id: m.u32(16),
                buffers: (m.u32(8) as usize).min(MIX_BUFFERS),
                volume: m.f32(0),
                into: m.u32(2340),
                splitter: m.u32(2344),
                gains: (0..MIX_BUFFERS)
                    .map(|from| std::array::from_fn(|to| m.f32(36 + (from * MIX_BUFFERS + to) * 4)))
                    .collect(),
            };
            match self.mixes.iter_mut().find(|m| only_changed && m.id == mix.id) {
                Some(old) => *old = mix,
                None => self.mixes.push(mix),
            }
        }
        at += mixes;
        self.sinks.clear();
        for i in 0..(sinks / SINK).min(self.sink_count) {
            const DEVICE: u8 = 1;
            let s = v.part(at + i * SINK, SINK);
            if s.u8(0) == DEVICE && s.u8(1) != 0 {
                let count = (s.u32(32 + 256) as usize).min(CHANNELS);
                self.sinks.push(Sink { inputs: (0..count).map(|i| s.u8(32 + 260 + i)).collect() });
            }
        }

        let mut parts: [Vec<u8>; 7] = Default::default();
        let [behavior_out, pools_out, voices_out, effects_out, sinks_out, performance_out, info_out] = &mut parts;
        for i in 0..pools / POOL {
            let state: u32 = match v.u32(pools_at + i * POOL + 16) {
                // Asked to go or to come, and done at once.
                2 => 3,
                4 => 5,
                _ => 0,
            };
            pools_out.extend(state.to_le_bytes());
            pools_out.extend([0; 12]);
        }
        for voice in self.voices.iter_mut().take(voices / VOICE) {
            voice.is_seen = voice.waves[voice.current].waiting;
            voices_out.extend(voice.played.to_le_bytes());
            voices_out.extend(voice.consumed.to_le_bytes());
            voices_out.extend([0; 4]);
        }
        if effects != 0 {
            let size = if revision >= 9 { 0x90 } else { 0x10 };
            effects_out.resize(self.effect_count * size, 0);
            effects_out.chunks_exact_mut(size).zip(&self.effects).for_each(|(out, e)| out[0] = e.status());
        }
        sinks_out.resize(sinks / SINK * 32, 0);
        performance_out.resize(16, 0);
        behavior_out.resize(176, 0);
        if revision >= 5 {
            info_out.extend(self.steps.to_le_bytes());
            info_out.extend([0; 8]);
        }
        let sizes = parts.each_ref().map(|p| p.len() as u32);
        let mut header = [0u32; HEADER / 4];
        header[0] = v.u32(0);
        for (place, size) in [1, 2, 3, 5, 7, 8, 10].into_iter().zip(sizes) {
            header[place] = size;
        }
        header[HEADER / 4 - 1] = HEADER as u32 + sizes.iter().sum::<u32>();
        let mut out: Vec<u8> = header.iter().flat_map(|v| v.to_le_bytes()).collect();
        let [behavior, pools, voices, effects, sinks, performance, info] = parts;
        [pools, voices, effects, sinks, performance, behavior, info].iter().for_each(|p| out.extend(p));
        out
    }

    fn play(&mut self, mem: &Memory) -> Vec<Frame<2>> {
        self.steps += 1;
        let samples = self.samples;
        let mut mixed: Vec<Vec<Vec<f32>>> = self.mixes.iter().map(|m| vec![vec![0.0; samples]; m.buffers]).collect();
        for voice in self.voices.iter_mut().filter(|v| v.used && v.state as u32 == STARTED) {
            let gains: [[f32; MIX_BUFFERS]; CHANNELS] = std::array::from_fn(|c| {
                let id = voice.channel_ids[c] as usize;
                let gains = self.channels.get(id).filter(|_| c < voice.channels);
                gains.map_or([0.0; MIX_BUFFERS], |g| g.map(|g| g * voice.volume))
            });
            // Sudden changes would crackle.
            let before = voice.gains.replace(Box::new(gains)).unwrap_or(Box::new(gains));
            let sound = voice.play(mem, self.rate, samples);
            if self.splitters.has(voice.splitter) {
                // One way after the other belongs to the next channel.
                let ways: Vec<_> = self.splitters.ways(voice.splitter).collect();
                voice.ways.resize(ways.last().map_or(0, |w| w.0 + 1), [f32::NAN; MIX_BUFFERS]);
                for (place, way) in ways {
                    let Some(mix) = self.mixes.iter().position(|m| m.used && m.id == way.mix) else { continue };
                    let channel = place % voice.channels.max(1);
                    let gains = way.gains.map(|g| g * voice.volume);
                    let before = std::mem::replace(&mut voice.ways[place], gains);
                    for (out, (from, to)) in mixed[mix].iter_mut().zip(before.into_iter().zip(gains)) {
                        let from = if from.is_nan() { to } else { from };
                        add_channel(out, &sound, channel, from, to);
                    }
                }
                continue;
            }
            let Some(mix) = self.mixes.iter().position(|m| m.used && m.id == voice.mix) else { continue };
            for c in 0..voice.channels {
                for (buffer, out) in mixed[mix].iter_mut().enumerate() {
                    add_channel(out, &sound, c, before[c][buffer], gains[c][buffer]);
                }
            }
        }

        // Those that are furthest from the last mix come first.
        const LAST: u32 = 0;
        let find = |id: u32| self.mixes.iter().position(|o| o.used && o.id == id);
        let next = |i: usize| {
            let m = &self.mixes[i];
            find(m.into).filter(|_| m.id != LAST)
        };
        // Each has to be further than all that it goes into. If they go in circles, this ends anyway.
        let mut depths = vec![0usize; self.mixes.len()];
        for _ in 0..self.mixes.len() {
            let mut changed = false;
            for i in 0..self.mixes.len() {
                let ways = self.splitters.ways(self.mixes[i].splitter).filter_map(|(_, w)| find(w.mix));
                let ways = ways.filter(|_| self.mixes[i].id != LAST);
                let deepest = ways.chain(next(i)).map(|n| depths[n] + 1).max().unwrap_or(0);
                changed |= deepest > depths[i];
                depths[i] = depths[i].max(deepest);
            }
            if !changed {
                break;
            }
        }
        let mut order_of_effects: Vec<usize> = (0..self.effects.len()).collect();
        order_of_effects.sort_by_key(|&i| self.effects[i].order);
        let mut order: Vec<usize> = (0..self.mixes.len()).filter(|&i| self.mixes[i].used).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(depths[i]));
        for i in order {
            let mix = &self.mixes[i];
            for &e in &order_of_effects {
                if self.effects[e].mix == mix.id {
                    self.effects[e].run(mem, self.rate, &mut mixed[i]);
                }
            }
            if mix.id != LAST && self.splitters.has(mix.splitter) {
                let from = std::mem::take(&mut mixed[i]);
                for (place, way) in self.splitters.ways(mix.splitter).filter(|_| !from.is_empty()) {
                    let Some(into) = find(way.mix).filter(|&n| n != i) else { continue };
                    let from = &from[place % from.len()];
                    for (to, gain) in mixed[into].iter_mut().zip(way.gains).filter(|(_, g)| *g != 0.0) {
                        to.iter_mut().zip(from).for_each(|(to, from)| *to += from * gain * mix.volume);
                    }
                }
                continue;
            }
            let Some(into) = next(i) else { continue };
            let from = std::mem::take(&mut mixed[i]);
            for (from, gains) in from.iter().zip(&mix.gains) {
                for (to, gain) in mixed[into].iter_mut().zip(gains).filter(|(_, g)| **g != 0.0) {
                    to.iter_mut().zip(from).for_each(|(to, from)| *to += from * gain * mix.volume);
                }
            }
        }

        let Some(last) = self.mixes.iter().position(|m| m.used && m.id == LAST) else { return Vec::new() };
        let (buffers, volume) = (&mixed[last], self.mixes[last].volume);
        let mut out = vec![[0.0; 2]; samples];
        for sink in &self.sinks {
            for (i, out) in out.iter_mut().enumerate() {
                let mut wide = [0.0; CHANNELS];
                for (wide, &input) in wide.iter_mut().zip(&sink.inputs) {
                    *wide = buffers.get(input as usize).map_or(0.0, |b| b[i] * volume);
                }
                let [left, right] = to_stereo(&wide[..sink.inputs.len()]);
                *out = [loud(out[0] + left), loud(out[1] + right)];
            }
        }
        if self.rate == RATE {
            return out;
        }
        self.resampler.run(self.rate as f64 / RATE as f64, STEP, |_, all| all.append(&mut out))
    }
}

/// Writes names that each take a fixed room, and returns how many there was room for.
fn write_names(p: &mut Process, (at, size): (u64, u64), names: &[&str]) -> u32 {
    let mut written = 0;
    for (i, name) in names.iter().enumerate().take(size as usize / NAME_SIZE) {
        let mut bytes = [0; NAME_SIZE];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        if p.mem.write_bytes(at + (i * NAME_SIZE) as u64, &bytes).is_err() {
            break;
        }
        written += 1;
    }
    written
}

/// `audout:u`
pub fn outputs(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const NAME: &str = "DeviceOut";
    match request.command {
        0 | 2 => reply.u32(write_names(p, request.output(0), &[NAME])),
        1 | 3 => {
            let rate = match request.u32(0) {
                0 => RATE,
                rate @ (32000 | 48000) => rate,
                _ => return Err(INVALID_RATE),
            };
            let channels = match request.u32(4) & 0xffff {
                6 => 6,
                _ => 2,
            };
            write_names(p, request.output(0), &[NAME]);
            let output = Rc::new(RefCell::new(Output {
                rate,
                channels,
                state: STOPPED,
                volume: 1.0,
                event: p.new_event(false),
                queued: VecDeque::new(),
                released: VecDeque::new(),
                played: 0,
                resampler: Resampler::default(),
            }));
            p.system.audio.outputs.push(Rc::downgrade(&output));
            p.start_sound();
            [rate, channels as u32, PCM16 as u32, STOPPED].into_iter().for_each(|v| reply.u32(v));
            reply.service(OutputService(output));
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

struct OutputService(Rc<RefCell<Output>>);

impl Service for OutputService {
    fn name(&self) -> &'static str {
        "audout output"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        let mut o = self.0.borrow_mut();
        match request.command {
            0 => reply.u32(o.state),
            1 => o.state = STARTED,
            2 => {
                o.state = STOPPED;
                let tags: Vec<u64> = o.queued.drain(..).map(|b| b.tag).collect();
                o.released.extend(tags);
                p.signal(Some(o.event));
            }
            3 | 7 => {
                if o.queued.len() == Output::MOST_QUEUED {
                    return Err(TOO_MANY_BUFFERS);
                }
                let field = |i: u64| p.mem.read(request.input(0).0 + i * 8).map_or(0, u64::from_le_bytes);
                let (at, room, size, offset) = (field(1), field(2), field(3), field(4));
                let frames = size.min(room) as usize / (o.channels * 2);
                o.queued.push_back(Queued { tag: request.u64(0), at: at.wrapping_add(offset), frames, played: 0 });
            }
            4 => reply.copy(o.event),
            5 | 8 => {
                let (at, size) = request.output(0);
                let count = o.released.len().min(size as usize / 8);
                let mut tags: Vec<u8> = o.released.drain(..count).flat_map(u64::to_le_bytes).collect();
                // Programs that ask for one only look at this, not at how many there are.
                tags.resize((size as usize / 8).clamp(count, Output::MOST_QUEUED) * 8, 0);
                p.mem.write_bytes(at, &tags).map_err(|_| INVALID_ARGUMENT)?;
                reply.u32(count as u32);
            }
            6 => reply.u8(o.queued.iter().any(|b| b.tag == request.u64(0)) as u8),
            9 => reply.u32(o.queued.len() as u32),
            10 => reply.u64(o.played),
            11 => {
                let tags: Vec<u64> = o.queued.drain(..).map(|b| b.tag).collect();
                reply.u8(!tags.is_empty() as u8);
                o.released.extend(tags);
                p.signal(Some(o.event));
            }
            12 => o.volume = f32::from_bits(request.u32(0)).clamp(0.0, 1.0),
            13 => reply.u32(o.volume.to_bits()),
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

/// `audren:u`
pub fn renderers(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            let event = p.new_event(false);
            let renderer = Rc::new(RefCell::new(Renderer::new(request, event)?));
            p.system.audio.renderers.push(Rc::downgrade(&renderer));
            p.start_sound();
            reply.service(RendererService(renderer));
        }
        // Memory for the real one to work in. This one brings its own, so it asks for as little as possible:
        // some games have a buffer of a fixed size for it.
        1 => reply.u64(renegadecpu::mem::PAGE_SIZE),
        2 | 4 => reply.service(Simple { name: "audio device", run: device }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

struct RendererService(Rc<RefCell<Renderer>>);

impl Service for RendererService {
    fn name(&self) -> &'static str {
        "audio renderer"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        const LARGEST: u64 = 0x100_0000;
        let mut r = self.0.borrow_mut();
        match request.command {
            0 => reply.u32(r.rate),
            1 => reply.u32(r.samples as u32),
            2 => reply.u32(r.mix_buffers),
            3 => reply.u32(if r.started { STARTED } else { STOPPED }),
            4 | 10 => {
                let (at, size) = request.input(0);
                if size > LARGEST {
                    return Err(INVALID_ARGUMENT);
                }
                let mut bytes = vec![0; size as usize];
                p.mem.read_bytes(at, &mut bytes).map_err(|_| INVALID_ARGUMENT)?;
                let answer = r.update(&bytes);
                let (at, size) = request.output(0);
                let count = answer.len().min(size as usize);
                p.mem.write_bytes(at, &answer[..count]).map_err(|_| INVALID_ARGUMENT)?;
            }
            5 => r.started = true,
            6 => r.started = false,
            7 => reply.copy(r.event),
            8 => r.limit = request.u32(0),
            9 => reply.u32(r.limit),
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

fn device(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const TV: &str = "AudioTvOutput";
    const NAMES: [&str; 3] = ["AudioStereoJackOutput", "AudioBuiltInSpeakerOutput", TV];
    match request.command {
        0 | 6 | 14 => reply.u32(write_names(p, request.output(0), &NAMES)),
        1 | 7 => {}
        2 | 8 => reply.u32(1f32.to_bits()),
        3 | 10 | 13 => {
            write_names(p, request.output(0), &[TV]);
        }
        4 | 11 | 12 => {
            let event = p.new_event(false);
            reply.copy(event);
        }
        5 => reply.u32(2),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use renegadecpu::mem::Perm;

    const AT: u64 = 0x10000;

    fn memory(data: &[u8]) -> Memory {
        let mem = Memory::without_window();
        mem.map(AT, 0x10000, Perm::RW, 0).unwrap();
        mem.write_bytes(AT, data).unwrap();
        mem
    }

    fn put(bytes: &mut [u8], at: usize, v: u32) {
        bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// What libnx sends for one voice that plays into the last mix, twice as loud on the left as on the right.
    fn wishes(format: u8, rate: u32, samples: u32, new: bool) -> Vec<u8> {
        let sizes = [16, 4 * 32, 0x170, 0x70, 0, 0x930, 0x140, 16];
        let mut b = vec![0; 64 + sizes.iter().sum::<usize>()];
        let total = b.len() as u32;
        put(&mut b, 0, 0x3456_4552);
        sizes.iter().enumerate().for_each(|(i, &s)| put(&mut b, 4 + i * 4, s as u32));
        put(&mut b, 60, total);
        put(&mut b, 80 + 16, 4);
        let channel = 80 + 128;
        put(&mut b, channel + 4, 1f32.to_bits());
        put(&mut b, channel + 8, 0.5f32.to_bits());
        b[channel + 100] = 1;
        let voice = channel + 0x70;
        b[voice + 8..voice + 12].copy_from_slice(&[new as u8, 1, 0, format]);
        put(&mut b, voice + 12, rate);
        put(&mut b, voice + 24, 1);
        put(&mut b, voice + 28, 1f32.to_bits());
        put(&mut b, voice + 32, 1f32.to_bits());
        put(&mut b, voice + 72, AT as u32 + 0x8000);
        put(&mut b, voice + 96, AT as u32);
        put(&mut b, voice + 96 + 20, samples);
        b[voice + 96 + 26] = !new as u8;
        let mix = voice + 0x170;
        put(&mut b, mix, 1f32.to_bits());
        put(&mut b, mix + 8, 2);
        b[mix + 12] = 1;
        let sink = mix + 0x930;
        b[sink..sink + 2].copy_from_slice(&[1, 1]);
        put(&mut b, sink + 32 + 256, 2);
        b[sink + 32 + 260 + 1] = 1;
        b
    }

    fn renderer() -> Renderer {
        let data = [48000, 240, 2, 0, 1, 1, 0].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
        Renderer::new(&Request { data, ..Request::default() }, Object::Event(0)).unwrap()
    }

    #[test]
    fn voices_play_and_report_what_they_used() {
        let samples: Vec<u8> = (0..300i16).flat_map(|i| (i * 100).to_le_bytes()).collect();
        let mem = memory(&samples);
        let mut r = renderer();
        let answer = r.update(&wishes(PCM16, 48000, 300, true));
        assert_eq!(answer.len(), Bytes(&answer).u32(60) as usize);
        assert_eq!(Bytes(&answer).u32(64), 5, "memory is attached");
        // The resampler is two samples behind.
        let out = r.play(&mem);
        assert_eq!((out[2], out[239]), ([0.0, 0.0], [23700.0, 11850.0]));
        let out = r.play(&mem);
        assert_eq!((out[61], out[62], out[239]), ([29900.0, 14950.0], [0.0; 2], [0.0; 2]));
        let answer = r.update(&wishes(PCM16, 48000, 300, false));
        let voice = Bytes(&answer);
        assert_eq!((voice.u64(64 + 64), voice.u32(64 + 64 + 8)), (300, 1), "played and consumed");
    }

    #[test]
    fn unused_channels_change_nothing() {
        let data = [48000, 240, 2, 0, 2, 1, 0].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
        let mut r = Renderer::new(&Request { data, ..Request::default() }, Object::Event(0)).unwrap();
        let one = wishes(PCM16, 48000, 300, true);
        let at = 64 + 16 + 4 * 32 + 0x70;
        let mut both = [&one[..at], &[0; 0x70], &one[at..]].concat();
        put(&mut both, 4 + 3 * 4, 2 * 0x70);
        let total = both.len() as u32;
        put(&mut both, 60, total);
        r.update(&both);
        assert_eq!(r.channels[0][..2], [1.0, 0.5]);
    }

    /// As later programs do: the voice goes through a splitter into a second mix, and only that mix is sent again.
    #[test]
    fn splitters_and_changed_mixes() {
        let data = [48000, 240, 2, 1, 1, 1, 0].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
        let mut r = Renderer::new(&Request { data, ..Request::default() }, Object::Event(0)).unwrap();
        let samples: Vec<u8> = (0..960i16).flat_map(|_| 1000i16.to_le_bytes()).collect();
        let mem = memory(&samples);
        let whole = wishes(PCM16, 48000, 900, true);
        let mix_at = 64 + 16 + 4 * 32 + 0x70 + 0x170;
        let (before, rest) = whole.split_at(mix_at);
        let (last, after) = rest.split_at(0x930);
        let build = |mixes: &[Vec<u8>]| {
            let mut splitters = vec![0; 32 + 16 + 4 + 12 + 112];
            splitters[..4].copy_from_slice(b"SNDH");
            splitters[32..36].copy_from_slice(b"SNDI");
            put(&mut splitters, 32 + 12, 1);
            splitters[64..68].copy_from_slice(b"SNDD");
            put(&mut splitters, 64 + 8, 0.5f32.to_bits());
            put(&mut splitters, 64 + 104, 7);
            splitters[64 + 108] = 1;
            let mut count = vec![0; 32];
            put(&mut count, 4, mixes.len() as u32);
            let mixes = [count, mixes.concat()].concat();
            let mut b = [before, &splitters, &mixes, after].concat();
            put(&mut b, 4 + 5 * 4, mixes.len() as u32);
            let total = b.len() as u32;
            put(&mut b, 60, total);
            b
        };
        let mut second = last.to_vec();
        put(&mut second, 16, 7);
        put(&mut second, 36 + 4, 1f32.to_bits());
        put(&mut second, 0x928, u32::MAX);
        let mut last = last.to_vec();
        put(&mut last, 0x928, u32::MAX);
        r.update(&build(&[last, second.clone()]));
        assert_eq!(r.play(&mem)[100], [0.0, 500.0]);
        // Half as loud, and the last mix is as it was.
        put(&mut second, 0, 0.5f32.to_bits());
        let mut again = build(&[second]);
        let voice = 64 + 16 + 4 * 32 + 0x70;
        again[voice + 8] = 0;
        again[voice + 96 + 26] = 1;
        r.update(&again);
        assert_eq!(r.play(&mem)[100], [0.0, 250.0]);
    }

    #[test]
    fn slower_voices_are_stretched() {
        let samples: Vec<u8> = (0..300i16).flat_map(|i| (i * 100).to_le_bytes()).collect();
        let mut r = renderer();
        r.update(&wishes(PCM16, 24000, 300, true));
        let out = r.play(&memory(&samples));
        assert_eq!((out[4][0], out[5][0], out[6][0]), (0.0, 50.0, 100.0));
    }

    #[test]
    fn adpcm_adds_corrections_to_its_guess() {
        // Corrections of 1 and -1 times 16, on top of the last sample.
        let mem = memory(&[0x14, 0x1f, 0x11, 0, 0, 0, 0, 0]);
        mem.write_bytes(AT + 0x8000 + 4, &2048i16.to_le_bytes()).unwrap();
        let mut r = renderer();
        r.update(&wishes(ADPCM, 48000, 14, true));
        let out: Vec<f32> = r.play(&mem)[2..8].iter().map(|f| f[0]).collect();
        assert_eq!(out, [16.0, 0.0, 16.0, 32.0, 32.0, 32.0]);
    }

    #[test]
    fn the_last_wave_plays_until_it_is_seen() {
        let mem = memory(&[0; 64]);
        let wave = Wave { at: AT, end: 8, waiting: true, ..Wave::default() };
        let mut voice = Voice { format: PCM16, channels: 1, ..Voice::default() };
        (voice.waves[0], voice.waves[1]) = (wave, wave);
        let mut out = Vec::new();
        voice.pull(&mem, 100, &mut out);
        assert_eq!((voice.consumed, voice.played, voice.current, out.len()), (1, 16, 1, 100));
        voice.is_seen = true;
        voice.pull(&mem, 100, &mut out);
        assert_eq!((voice.consumed, voice.played), (2, 16));
    }

    #[test]
    fn outputs_release_their_buffers() {
        let samples: Vec<u8> = [1000i16, -1000].repeat(240).iter().flat_map(|s| s.to_le_bytes()).collect();
        let mem = memory(&samples);
        let mut o = Output {
            rate: RATE,
            channels: 2,
            state: STARTED,
            volume: 0.5,
            event: Object::Event(0),
            queued: [Queued { tag: 7, at: AT, frames: 240, played: 0 }].into(),
            released: VecDeque::new(),
            played: 0,
            resampler: Resampler::default(),
        };
        assert_eq!(o.play(&mem)[2..], [[500.0, -500.0]; 238]);
        assert_eq!((o.released, o.played), ([7].into(), 240));
    }
}
