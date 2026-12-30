// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/opus.rs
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

//! `hwopus`: decodes compressed sound. The decoding itself is done by the `ropus` crate.

use ropus::OpusMSDecoder;

use crate::ipc::{Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

type Answer = Result<(), u32>;

const BAD_SETTINGS: u32 = 1001 | 6 << 9;
const BAD_PACKET: u32 = 111 | 6 << 9;
/// In front of each packet: its size, and what the decoder should end up with. Both have the largest byte first.
const HEADER: u64 = 8;
/// More than any packet has: 120 ms at 48 kHz.
const MOST_SAMPLES: usize = 5760;

/// What a decoder is opened with.
struct Settings {
    rate: u32,
    channels: usize,
    streams: usize,
    stereo_streams: usize,
    /// The channel of the streams that each channel gets its sound from, or 255 for none.
    mapping: Vec<u8>,
}

impl Settings {
    fn simple(rate: u32, channels: u32) -> Settings {
        // More than two are refused later.
        let channels = channels.min(3) as usize;
        Settings { rate, channels, streams: 1, stereo_streams: channels / 2, mapping: (0..channels as u8).collect() }
    }

    fn one(request: &Request) -> Settings {
        Settings::simple(request.u32(0), request.u32(4))
    }

    /// For several streams at once, which come in a buffer.
    fn many(p: &mut Process, request: &Request, mapping_at: u64) -> Result<Settings, u32> {
        let at = [request.input(0).0, request.input_at(0).0].into_iter().find(|&at| at != 0).ok_or(BAD_SETTINGS)?;
        let word = |i: u64| p.mem.read(at + i * 4).map(u32::from_le_bytes).map_err(|_| result::INVALID_ADDRESS);
        let [rate, channels, streams, stereo_streams] = [word(0)?, word(1)?, word(2)?, word(3)?];
        if !(1..=255).contains(&channels) {
            return Err(BAD_SETTINGS);
        }
        let mut mapping = vec![0; channels as usize];
        p.mem.read_bytes(at + mapping_at, &mut mapping).map_err(|_| result::INVALID_ADDRESS)?;
        let [channels, streams, stereo_streams] = [channels, streams, stereo_streams].map(|n| n as usize);
        Ok(Settings { rate, channels, streams, stereo_streams, mapping })
    }
}

pub fn service(p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
    /// More than any decoder needs. Ours has its memory elsewhere.
    const WORK_BUFFER: u32 = 0x3_0000;
    let settings = match request.command {
        0 | 4 => Settings::one(request),
        2 => Settings::many(p, request, 0x10)?,
        // These have flags before the mapping.
        6 => Settings::many(p, request, 0x18)?,
        1 | 3 | 5 | 7..=9 => {
            reply.u32(WORK_BUFFER);
            return Ok(());
        }
        _ => return Err(UNKNOWN_COMMAND),
    };
    let decoder = Decoder::new(&settings).ok_or(BAD_SETTINGS)?;
    renegadelog::once!(Info, Sound, "Decoding Opus with {} channels at {} Hz", settings.channels, settings.rate);
    reply.service(decoder);
    Ok(())
}

struct Decoder {
    decoder: Box<OpusMSDecoder>,
    channels: usize,
    packet: Vec<u8>,
    samples: Vec<i16>,
}

impl Decoder {
    fn new(s: &Settings) -> Option<Decoder> {
        let [channels, streams, stereo_streams] = [s.channels, s.streams, s.stereo_streams].map(|n| n as i32);
        let is_known = matches!(s.rate, 8000 | 12000 | 16000 | 24000 | 48000);
        let decoder = is_known.then(|| OpusMSDecoder::new(s.rate as i32, channels, streams, stereo_streams, &s.mapping));
        let samples = vec![0; MOST_SAMPLES * s.channels];
        Some(Decoder { decoder: Box::new(decoder?.ok()?), channels: s.channels, packet: Vec::new(), samples })
    }

    /// Decodes the packet that is there, and returns how many samples each channel got.
    fn decode(&mut self) -> Option<usize> {
        let (packet, most) = (&self.packet[..], MOST_SAMPLES as i32);
        let samples = self.decoder.decode(Some(packet), packet.len() as i32, &mut self.samples, most, false);
        samples.ok().map(|n| n as usize)
    }
}

impl Service for Decoder {
    fn name(&self) -> &'static str {
        "opus decoder"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Answer {
        match request.command {
            0 | 2 | 4..=9 => {}
            1 | 3 => return Ok(()),
            _ => return Err(UNKNOWN_COMMAND),
        }
        let start = std::time::Instant::now();
        let ((from, space), (to, room)) = (request.input(0), request.output(0));
        let size = p.mem.read(from).map(u32::from_be_bytes).map_err(|_| result::INVALID_ADDRESS)? as u64;
        if size == 0 || HEADER + size > space {
            return Err(BAD_PACKET);
        }
        self.packet.resize(size as usize, 0);
        p.mem.read_bytes(from + HEADER, &mut self.packet).map_err(|_| result::INVALID_ADDRESS)?;
        if request.command >= 6 && request.u32(0) & 0xff != 0 {
            self.decoder.reset();
        }
        let Some(samples) = self.decode() else {
            renegadelog::once!(Warning, Sound, "An Opus packet cannot be decoded");
            return Err(BAD_PACKET);
        };
        let decoded = &self.samples[..samples * self.channels];
        if decoded.len() as u64 * 2 > room {
            return Err(BAD_PACKET);
        }
        let bytes: Vec<u8> = decoded.iter().flat_map(|s| s.to_le_bytes()).collect();
        p.mem.write_bytes(to, &bytes).map_err(|_| result::INVALID_ADDRESS)?;
        reply.u32((HEADER + size) as u32);
        reply.u32(samples as u32);
        if request.command >= 4 {
            // How long it took, in microseconds.
            reply.u64(start.elapsed().as_micros().max(1) as u64);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of 440 Hz as packets of 20 ms, each after its size.
    const TONE: &[u8] = include_bytes!("../../tests/guest/tone.opus");

    /// How often each channel changes from below zero to above it in the last 200 ms, and its loudest sample there.
    fn play(settings: &Settings, packet: impl Fn(&[u8]) -> Vec<u8>) -> Vec<(usize, i16)> {
        let mut decoder = Decoder::new(settings).unwrap();
        let (mut rest, mut sound) = (TONE, Vec::new());
        while let Some((size, after)) = rest.split_first_chunk() {
            let (this, after) = after.split_at(u16::from_le_bytes(*size) as usize);
            decoder.packet = packet(this);
            assert_eq!(decoder.decode(), Some(settings.rate as usize / 50));
            sound.extend_from_slice(&decoder.samples[..settings.rate as usize / 50 * settings.channels]);
            rest = after;
        }
        let end = &sound[sound.len() - settings.rate as usize / 5 * settings.channels..];
        let of = |c| end.iter().skip(c).step_by(settings.channels).copied().collect::<Vec<i16>>();
        let channel = |c| of(c).windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        (0..settings.channels).map(|c| (channel(c), of(c).into_iter().max().unwrap())).collect()
    }

    #[test]
    fn a_tone_comes_out() {
        for (rate, channels) in [(48000, 1), (48000, 2), (24000, 1)] {
            for (waves, loudest) in play(&Settings::simple(rate, channels), <[u8]>::to_vec) {
                assert!((87..=89).contains(&waves) && (9000..11000).contains(&loudest), "{waves} {loudest}");
            }
        }
    }

    #[test]
    fn streams_go_to_their_channels() {
        // Two streams, of which only the second has the tone. The third channel is silent.
        let settings = Settings { rate: 48000, channels: 3, streams: 2, stereo_streams: 0, mapping: vec![1, 0, 255] };
        // All but the last stream tell their size after the first byte. A size of 0 is a pause.
        let both = |p: &[u8]| [&[p[0], 0], p].concat();
        let heard = play(&settings, both);
        assert!((87..=89).contains(&heard[0].0) && heard[0].1 > 9000, "{heard:?}");
        assert!(heard[1].1 < 500 && heard[2] == (0, 0), "{heard:?}");
    }

    #[test]
    fn bad_packets_and_settings() {
        assert!(Decoder::new(&Settings::simple(44100, 2)).is_none() && Decoder::new(&Settings::simple(48000, 3)).is_none());
        let mut decoder = Decoder::new(&Settings::simple(48000, 2)).unwrap();
        // More than 120 ms.
        decoder.packet = vec![31 << 3 | 3, 63];
        assert_eq!(decoder.decode(), None);
    }
}
