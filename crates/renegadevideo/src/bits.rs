// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadevideo/src/bits.rs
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

//! Writing bits, for the headers that decoders want to read and the console does not keep.

#[derive(Default)]
pub struct Bits {
    data: Vec<u8>,
    /// How many bits of the last byte are used, where 0 means all.
    used: u32,
}

impl Bits {
    pub fn flag(&mut self, on: bool) {
        if self.used == 0 {
            self.data.push(0);
        }
        if let Some(last) = self.data.last_mut() {
            *last |= (on as u8) << (7 - self.used);
        }
        self.used = (self.used + 1) % 8;
    }

    /// The lowest `count` bits, the highest of them first.
    pub fn put(&mut self, value: u32, count: u32) {
        (0..count).rev().for_each(|i| self.flag(value.checked_shr(i).unwrap_or(0) & 1 != 0));
    }

    /// The way of H.264 and H.265 to write a number that is mostly small.
    pub fn ue(&mut self, value: u32) {
        let more = value.saturating_add(1);
        let count = 32 - more.leading_zeros();
        self.put(0, count - 1);
        self.put(more, count);
    }

    /// The same for numbers with a sign.
    pub fn se(&mut self, value: i32) {
        self.ue(if value > 0 { value as u32 * 2 - 1 } else { value.unsigned_abs() * 2 });
    }

    /// Ends a unit of a stream and adds it to one, behind a start code and its header.
    pub fn finish(mut self, header: &[u8], stream: &mut Vec<u8>) {
        self.flag(true);
        stream.extend([0, 0, 0, 1]);
        stream.extend(header);
        let mut zeros = 0;
        for &byte in &self.data {
            // Nothing inside may look like a start code.
            if zeros == 2 && byte <= 3 {
                stream.push(3);
                zeros = 0;
            }
            stream.push(byte);
            zeros = if byte == 0 { zeros + 1 } else { 0 };
        }
    }
}

/// Reads the start of a slice header, which is all that is needed of it.
pub struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    pub fn new(data: &[u8]) -> Reader<'_> {
        Reader { data, at: 0 }
    }

    pub fn flag(&mut self) -> bool {
        let byte = self.data.get(self.at / 8).copied().unwrap_or(0);
        self.at += 1;
        byte >> (7 - (self.at - 1) % 8) & 1 != 0
    }

    pub fn ue(&mut self) -> u32 {
        let mut zeros = 0;
        while !self.flag() {
            zeros += 1;
            if zeros > 31 {
                return 0;
            }
        }
        (1u32 << zeros) - 1 + (0..zeros).fold(0, |v, _| v << 1 | self.flag() as u32)
    }
}

/// The units of a stream, without their start codes.
pub fn units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let starts = stream.windows(3).enumerate().filter(|(_, w)| *w == [0, 0, 1]).map(|(i, _)| i + 3);
    let mut starts = starts.peekable();
    std::iter::from_fn(move || {
        let start = starts.next()?;
        let end = starts.peek().map_or(stream.len(), |&next| next - 3);
        Some(&stream[start..end])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_come_back() {
        let mut bits = Bits::default();
        for value in [0, 1, 2, 7, 8, 255, 70000] {
            bits.ue(value);
        }
        bits.put(0b101, 3);
        let mut reader = Reader::new(&bits.data);
        assert_eq!([(); 7].map(|_| reader.ue()), [0, 1, 2, 7, 8, 255, 70000]);
        assert_eq!([(); 3].map(|_| reader.flag()), [true, false, true]);
    }

    #[test]
    fn signs_are_known_values() {
        let mut bits = Bits::default();
        [0, 1, -1, 2, -2].into_iter().for_each(|v| bits.se(v));
        let mut reader = Reader::new(&bits.data);
        assert_eq!([(); 5].map(|_| reader.ue()), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn units_have_no_start_codes_inside() {
        let mut bits = Bits::default();
        bits.put(0, 32);
        bits.put(1, 8);
        let mut stream = Vec::new();
        bits.finish(&[0x67], &mut stream);
        assert_eq!(stream, [0, 0, 0, 1, 0x67, 0, 0, 3, 0, 0, 3, 1, 0x80]);
        let more = [&stream[..], &[0, 0, 1, 9, 9]].concat();
        assert_eq!(units(&more).map(|u| u[0]).collect::<Vec<_>>(), [0x67, 9]);
    }
}
