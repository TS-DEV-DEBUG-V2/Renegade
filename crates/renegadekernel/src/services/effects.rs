// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/effects.rs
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

//! Effects of the audio renderer, which change what is in the buffers of a mix. Echoes and halls are Renegade's own, and
//! follow the settings of the program rather than the exact sound of the console.

use renegadecpu::mem::Memory;

use super::audio::{Bytes, CHANNELS, MIX_BUFFERS};

pub const SIZE: usize = 0xc0;
const SETTINGS: usize = 0xa0;

const MIX: u8 = 1;
const OUTSIDE: u8 = 2;
const DELAY: u8 = 3;
const REVERB: u8 = 4;
const HALL: u8 = 5;
const FILTER: u8 = 6;
const LIMITER: u8 = 7;
const CAPTURE: u8 = 8;
const COMPRESSOR: u8 = 9;

const LOUDEST: f32 = 32768.0;

/// Remembers samples for some time.
#[derive(Clone, Default)]
struct Line {
    samples: Vec<f32>,
    at: usize,
}

impl Line {
    fn fit(&mut self, length: usize) {
        if self.samples.len() != length.max(1) {
            self.samples = vec![0.0; length.max(1)];
            self.at = 0;
        }
    }

    /// What came in as long ago as the line is.
    fn oldest(&self) -> f32 {
        self.samples[self.at]
    }

    /// What came in that many samples ago.
    fn before(&self, count: usize) -> f32 {
        let length = self.samples.len();
        self.samples[(self.at + length - count.clamp(1, length)) % length]
    }

    fn push(&mut self, v: f32) {
        // Tiny numbers are slow to calculate with.
        self.samples[self.at] = if v.abs() < 1e-6 { 0.0 } else { v };
        self.at = (self.at + 1) % self.samples.len();
    }
}

#[derive(Clone, Default)]
struct State {
    /// The two samples before, going in and out, of each channel.
    filtered: [[f32; 4]; CHANNELS],
    lines: [Line; 4],
    low: [f32; CHANNELS],
    first: [Line; CHANNELS],
    /// How loud it is, and how much that is changed.
    level: f32,
    gain: Option<f32>,
}

#[derive(Clone, Default)]
pub struct Effect {
    kind: u8,
    on: bool,
    pub mix: u32,
    pub order: u32,
    settings: Vec<u8>,
    state: Box<State>,
}

/// What a hall sounds like.
struct Hall {
    /// In samples.
    wait: usize,
    decay: f32,
    /// How much shorter high tones sound, from 0 to 1.
    high: f32,
    early: f32,
    late: f32,
    dry: f32,
}

impl Effect {
    pub fn update(&mut self, v: Bytes) {
        if v.u8(1) != 0 || v.u8(0) != self.kind {
            *self.state = State::default();
        }
        self.kind = v.u8(0);
        self.on = v.u8(2) != 0;
        self.mix = v.u32(4);
        self.order = v.u32(24);
        self.settings.clear();
        self.settings.extend((0..SETTINGS).map(|i| v.u8(32 + i)));
    }

    /// What the program is told about it.
    pub fn status(&self) -> u8 {
        const WORKS: u8 = 3;
        const RESTS: u8 = 4;
        if self.kind != 0 && self.on { WORKS } else { RESTS }
    }

    /// `buffers` are those of its mix.
    pub fn run(&mut self, mem: &Memory, rate: u32, buffers: &mut [Vec<f32>]) {
        let v = Bytes(&self.settings);
        let wide = matches!(self.kind, MIX | OUTSIDE | CAPTURE);
        let most = if wide { MIX_BUFFERS } else { CHANNELS };
        let count = match self.kind {
            MIX => v.u32(144) as usize,
            OUTSIDE | CAPTURE => v.u32(48) as usize,
            FILTER => v.u8(22) as usize,
            DELAY..=COMPRESSOR => v.u32(12) as usize >> 16,
            _ => return,
        };
        let count = count.min(most);
        let ways: Vec<(usize, usize)> = (0..count).map(|i| (v.u8(i) as usize, v.u8(most + i) as usize)).collect();
        let samples = buffers.first().map_or(0, Vec::len);
        if count == 0 || samples == 0 || ways.iter().any(|&(from, to)| from.max(to) >= buffers.len()) {
            return;
        }
        if self.kind == MIX {
            for (i, &(from, to)) in ways.iter().enumerate().filter(|_| self.on) {
                let gain = v.f32(48 + i * 4);
                for s in 0..samples {
                    let sample = buffers[from][s];
                    buffers[to][s] += sample * gain;
                }
            }
            return;
        }
        if matches!(self.kind, OUTSIDE | CAPTURE) {
            return outside(&v, mem, self.on, self.kind == OUTSIDE, &ways, buffers);
        }
        let input: Vec<Vec<f32>> = ways.iter().map(|w| buffers[w.0].clone()).collect();
        if !self.on {
            ways.iter().zip(input).for_each(|(w, sound)| buffers[w.1] = sound);
            return;
        }
        let mut output = input.clone();
        let state = &mut *self.state;
        // Numbers with 14 bits behind the point.
        let fixed = |at: usize| v.u32(at) as i32 as f32 / 16384.0;
        match self.kind {
            FILTER => {
                let [b0, b1, b2, a1, a2] = std::array::from_fn(|i| v.i16(12 + i * 2) as f32 / 16384.0);
                for (sound, [x1, x2, y1, y2]) in output.iter_mut().zip(&mut state.filtered) {
                    for sample in sound {
                        let y = b0 * *sample + b1 * *x1 + b2 * *x2 + a1 * *y1 + a2 * *y2;
                        (*x2, *x1, *y2, *y1) = (*x1, *sample, *y1, y.clamp(-LOUDEST * 4.0, LOUDEST * 4.0));
                        *sample = *y1;
                    }
                }
            }
            DELAY => {
                const LONGEST: u32 = 5000;
                let length = v.u32(20).min(LONGEST) as usize * rate as usize / 1000;
                let [into, back, out, dry, spread, low] = std::array::from_fn(|i| fixed(28 + i * 4));
                // It has to become silent some time.
                let back = back.clamp(-0.98, 0.98);
                let (spread, low) = (spread.clamp(0.0, 1.0), low.clamp(0.0, 1.0) * 0.95);
                state.first.iter_mut().take(count).for_each(|l| l.fit(length));
                for s in 0..samples {
                    let old: [f32; CHANNELS] = std::array::from_fn(|c| if c < count { state.first[c].oldest() } else { 0.0 });
                    for c in 0..count {
                        // Some of it goes over to the other side.
                        let other = old[if c ^ 1 < count { c ^ 1 } else { c }];
                        let echo = old[c] + (other - old[c]) * spread * 0.5;
                        let new = input[c][s] * into + echo * back;
                        state.low[c] = new + (state.low[c] - new) * low;
                        state.first[c].push(state.low[c]);
                        output[c][s] = input[c][s] * dry + old[c] * out;
                    }
                }
            }
            REVERB => {
                let hall = Hall {
                    wait: (fixed(28).clamp(0.0, 350.0) * rate as f32 / 1000.0) as usize,
                    decay: fixed(40),
                    high: fixed(44),
                    early: fixed(24) * fixed(52) * fixed(56),
                    late: fixed(36) * fixed(52) * fixed(56),
                    dry: fixed(60),
                };
                hall.run(state, rate, &input, &mut output);
            }
            HALL => {
                // Hundredths of a decibel.
                let loud = |v: f32| 10f32.powf(v.min(5000.0) / 2000.0);
                let hall = Hall {
                    wait: ((v.f32(56) + v.f32(60)).clamp(0.0, 0.4) * rate as f32) as usize,
                    decay: v.f32(32),
                    high: v.f32(36),
                    early: loud(v.f32(40) + v.f32(44)),
                    late: loud(v.f32(40) + v.f32(48)),
                    dry: v.f32(68),
                };
                hall.run(state, rate, &input, &mut output);
            }
            LIMITER => {
                let (rise, fall) = (v.f32(36).clamp(0.0, 1.0), v.f32(40).clamp(0.0, 1.0));
                let (most, into, out) = (v.f32(44).max(1e-3), v.f32(48), v.f32(52));
                for s in 0..samples {
                    let peak = input.iter().map(|i| (i[s] / LOUDEST * into).abs()).fold(0.0, f32::max);
                    state.level += (peak - state.level) * if peak > state.level { rise } else { fall };
                    let gain = if state.level > most { most / state.level } else { 1.0 };
                    for (output, input) in output.iter_mut().zip(&input) {
                        output[s] = (input[s] * into * gain).clamp(-most * LOUDEST, most * LOUDEST) * out;
                    }
                }
            }
            COMPRESSOR => {
                let loud = |v: f32| 10f32.powf(v.clamp(-120.0, 60.0) / 20.0);
                let (most, ratio) = (v.f32(20), v.f32(24).max(1.0));
                let (into, out) = (v.f32(36), loud(v.f32(48)));
                let (rise, fall) = (v.f32(40).clamp(0.0, 1.0), v.f32(44).clamp(0.0, 1.0));
                for s in 0..samples {
                    let power = input.iter().map(|i| (i[s] / LOUDEST).powi(2)).sum::<f32>() / count as f32;
                    state.level += (power - state.level) * into.clamp(0.0, 1.0);
                    let decibels = 10.0 * state.level.max(1e-10).log10();
                    let wanted = ((1.0 / ratio - 1.0) * (decibels - most)).min(0.0);
                    let before = state.gain.unwrap_or(0.0);
                    let now = before + (wanted - before) * if wanted < before { rise } else { fall };
                    state.gain = Some(now);
                    let gain = loud(now) * out;
                    output.iter_mut().for_each(|o| o[s] *= gain);
                }
            }
            _ => {}
        }
        ways.iter().zip(output).for_each(|(w, sound)| buffers[w.1] = sound);
    }
}

impl Hall {
    /// Four echoes of different lengths that go into each other, so that no single one can be heard.
    fn run(&self, state: &mut State, rate: u32, input: &[Vec<f32>], output: &mut [Vec<f32>]) {
        const LENGTHS: [f32; 4] = [0.0371, 0.0433, 0.0531, 0.0617];
        const EARLY: [f32; 4] = [0.0127, 0.0191, 0.0263, 0.0331];
        let rate = rate as f32;
        let decay = self.decay.clamp(0.05, 30.0);
        let high = self.high.clamp(0.05, 1.0);
        // Sixty decibels less after that time.
        let keep = LENGTHS.map(|l| 10f32.powf(-3.0 * l / decay));
        let early = EARLY.map(|t| self.wait + (t * rate) as usize);
        state.lines.iter_mut().zip(LENGTHS).for_each(|(line, l)| line.fit((l * rate) as usize));
        state.first[0].fit(early[3] + 1);
        let part = 1.0 / input.len() as f32;
        for s in 0..input[0].len() {
            state.first[0].push(input.iter().map(|i| i[s]).sum::<f32>() * part);
            let late = state.first[0].before(self.wait + 1);
            let old = [0, 1, 2, 3].map(|i| {
                let v = state.lines[i].oldest() * keep[i];
                state.low[i] += (v - state.low[i]) * (0.3 + 0.7 * high);
                state.low[i]
            });
            let half = old.iter().sum::<f32>() * 0.5;
            for (line, old) in state.lines.iter_mut().zip(old) {
                line.push(late * 0.5 + old - half);
            }
            for (c, output) in output.iter_mut().enumerate() {
                // Both sides hear something else.
                let side = [old[c % 4] - old[(c + 2) % 4], state.first[0].before(early[c % 4])];
                output[s] = input[c][s] * self.dry + side[0] * self.late + side[1] * self.early * 0.5;
            }
        }
    }
}

/// Sound that the program itself changes: it goes into memory, and what comes back is some steps old.
fn outside(v: &Bytes, mem: &Memory, on: bool, returns: bool, ways: &[(usize, usize)], buffers: &mut [Vec<f32>]) {
    /// Behind the places for the program and for the renderer.
    const STORAGE: u64 = 0x80;
    const PLACES: u64 = 0x40;
    let room = v.u32(56) as u64;
    let (to, from) = (v.u64(64), v.u64(80));
    let step = buffers[0].len() as u64;
    let place = |at: u64| mem.read(at).map_or(0, u32::from_le_bytes) as u64;
    if !on || room < step * ways.len() as u64 || to == 0 {
        for info in [Some(to), returns.then_some(from)].into_iter().flatten().filter(|&i| i != 0) {
            // A program may have unmapped it already.
            let _ = mem.write_bytes(info + PLACES, &[0; 16]);
        }
        for &(from, to) in ways.iter().filter(|_| returns) {
            buffers[to] = buffers[from].clone();
        }
        return;
    }
    let wrote = place(to + PLACES + 4) % room;
    let read = if returns { place(from + PLACES) % room } else { 0 };
    for (i, &(source, target)) in ways.iter().enumerate() {
        let first = step * i as u64;
        // In two pieces where the end of the memory is.
        let pieces = |start: u64| {
            let before_end = step.min(room - start);
            [(start, 0, before_end), (0, before_end, step - before_end)]
        };
        for (at, done, count) in pieces((wrote + first) % room) {
            let sound = &buffers[source][done as usize..(done + count) as usize];
            let bytes: Vec<u8> = sound.iter().flat_map(|&s| (s as i32).to_le_bytes()).collect();
            let _ = mem.write_bytes(to + STORAGE + at * 4, &bytes);
        }
        for (at, done, count) in pieces((read + first) % room).into_iter().filter(|_| returns) {
            let mut bytes = vec![0; count as usize * 4];
            let _ = mem.read_bytes(from + STORAGE + at * 4, &mut bytes);
            let sound = &mut buffers[target][done as usize..(done + count) as usize];
            for (s, b) in sound.iter_mut().zip(bytes.chunks_exact(4)) {
                *s = i32::from_le_bytes(b.try_into().unwrap()) as f32;
            }
        }
    }
    let next = |v: u64| (((v + step * ways.len() as u64) % room) as u32).to_le_bytes();
    let _ = mem.write_bytes(to + PLACES + 4, &next(wrote));
    if returns {
        let _ = mem.write_bytes(from + PLACES, &next(read));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use renegadecpu::mem::Perm;

    fn effect(kind: u8, settings: &[(usize, &[u8])]) -> Effect {
        let mut bytes = vec![0; SIZE];
        bytes[..3].copy_from_slice(&[kind, 1, 1]);
        for (at, v) in settings {
            bytes[32 + at..32 + at + v.len()].copy_from_slice(v);
        }
        let mut effect = Effect::default();
        effect.update(Bytes(&bytes));
        effect
    }

    fn number(mem: &Memory, at: u64) -> u32 {
        u32::from_le_bytes(mem.read(at).unwrap())
    }

    fn fixed(v: f32) -> [u8; 4] {
        ((v * 16384.0) as i32).to_le_bytes()
    }

    #[test]
    fn echoes_come_back_quieter() {
        let mem = Memory::without_window();
        let one = fixed(1.0);
        let mut echo = effect(DELAY, &[
            (12, &[1, 0, 1, 0]), (20, &5u32.to_le_bytes()), (28, &one), (32, &fixed(0.5)), (36, &one), (40, &one),
        ]);
        let mut heard = Vec::new();
        for step in 0..4 {
            let mut sound = vec![vec![0.0; 240]];
            sound[0][0] = if step == 0 { 1000.0 } else { 0.0 };
            echo.run(&mem, 48000, &mut sound);
            heard.push(sound[0][0].round());
        }
        assert_eq!(heard, [1000.0, 1000.0, 500.0, 250.0]);
    }

    #[test]
    fn halls_fade() {
        let mem = Memory::without_window();
        let one = 1f32.to_le_bytes();
        let mut hall = effect(HALL, &[(0, &[0, 1]), (6, &[0, 1]), (12, &[2, 0, 2, 0]), (32, &one), (36, &one)]);
        let mut loud = Vec::new();
        for step in 0..400 {
            let mut sound = vec![vec![if step < 10 { 8000.0 } else { 0.0 }; 240]; 2];
            hall.run(&mem, 48000, &mut sound);
            loud.push(sound.iter().flatten().fold(0f32, |a, b| a.max(b.abs())));
        }
        assert!(loud[20] > 100.0 && loud[399] < loud[20] / 100.0, "{} then {}", loud[20], loud[399]);
        assert!(loud.iter().all(|&l| l < LOUDEST));
    }

    #[test]
    fn programs_change_sound_themselves() {
        const TO: u64 = 0x10000;
        const FROM: u64 = 0x18000;
        let mem = Memory::without_window();
        mem.map(TO, 0x10000, Perm::RW, 0).unwrap();
        let mut aux = effect(OUTSIDE, &[
            (24, &[1]), (48, &1u32.to_le_bytes()), (56, &480u32.to_le_bytes()), (64, &TO.to_le_bytes()), (80, &FROM.to_le_bytes()),
        ]);
        mem.write_bytes(FROM + 0x80, &77i32.to_le_bytes()).unwrap();
        let mut sound = vec![vec![5.0; 240], vec![0.0; 240]];
        aux.run(&mem, 48000, &mut sound);
        assert_eq!((sound[1][0], sound[1][1]), (77.0, 0.0));
        assert_eq!(number(&mem, TO + 0x80 + 239 * 4), 5);
        assert_eq!((number(&mem, TO + 0x44), number(&mem, FROM + 0x40)), (240, 240));
        aux.run(&mem, 48000, &mut sound);
        assert_eq!(number(&mem, TO + 0x44), 0, "around the end");
    }

    #[test]
    fn mixes_and_filters() {
        let mem = Memory::without_window();
        let mut mix = effect(MIX, &[(24, &[1]), (48, &0.5f32.to_le_bytes()), (144, &1u32.to_le_bytes())]);
        let mut sound = vec![vec![100.0; 4], vec![1.0; 4]];
        mix.run(&mem, 48000, &mut sound);
        assert_eq!(sound[1], [51.0; 4]);
        // Half of this sample and half of the one before.
        let half = 8192i16.to_le_bytes();
        let mut filter = effect(FILTER, &[(6, &[1]), (12, &half), (14, &half), (22, &[1])]);
        filter.run(&mem, 48000, &mut sound);
        assert_eq!(sound[1], [50.0, 100.0, 100.0, 100.0]);
    }
}
