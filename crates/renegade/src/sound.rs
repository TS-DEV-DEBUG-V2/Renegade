// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/sound.rs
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

//! Playing sound on the host, and saving it to a file.

use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use renegadekernel::{Speaker, SOUND_RATE};

const CHANNELS: u16 = 2;
const FRAME: u16 = CHANNELS * 2;

/// The start of a WAV file with this many bytes of samples.
fn header(size: u32) -> Vec<u8> {
    let mut h = Vec::new();
    h.extend(b"RIFF");
    h.extend((36 + size).to_le_bytes());
    h.extend(b"WAVEfmt ");
    h.extend(16u32.to_le_bytes());
    h.extend(1u16.to_le_bytes());
    h.extend(CHANNELS.to_le_bytes());
    h.extend(SOUND_RATE.to_le_bytes());
    h.extend((SOUND_RATE * FRAME as u32).to_le_bytes());
    h.extend(FRAME.to_le_bytes());
    h.extend(16u16.to_le_bytes());
    h.extend(b"data");
    h.extend(size.to_le_bytes());
    h
}

/// How loud programs are, in percent.
pub static VOLUME: AtomicU32 = AtomicU32::new(100);

fn at_volume(samples: &[i16], volume: u32) -> Vec<i16> {
    samples.iter().map(|&s| (s as i32 * volume.min(100) as i32 / 100) as i16).collect()
}

/// Something that several programs can play through, one after the other.
#[derive(Clone)]
pub struct Sound(Arc<Mutex<dyn FnMut(&[i16]) + Send>>);

impl Sound {
    pub fn speaker(&self) -> Speaker {
        let shared = self.0.clone();
        Box::new(move |samples| {
            let samples = at_volume(samples, VOLUME.load(Ordering::Relaxed));
            (*shared.lock().unwrap_or_else(PoisonError::into_inner))(&samples)
        })
    }

    pub fn file(path: &Path) -> io::Result<Sound> {
        let mut file = File::create(path)?;
        file.write_all(&header(0))?;
        let mut size = 0u32;
        let mut save = move |samples: &[i16]| -> io::Result<()> {
            let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            file.write_all(&bytes)?;
            size += bytes.len() as u32;
            // The file is whole after every piece.
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header(size))?;
            file.seek(SeekFrom::End(0)).map(|_| ())
        };
        let mut failed = false;
        Ok(Sound(Arc::new(Mutex::new(move |samples: &[i16]| {
            if let Some(error) = (!failed).then(|| save(samples).err()).flatten() {
                renegadelog::error!(Sound, "The sound cannot be saved: {error}");
                failed = true;
            }
        }))))
    }

    /// The speakers of the host, if there are any.
    #[cfg(windows)]
    pub fn host() -> Option<Sound> {
        let mut device = windows::Device::open()?;
        Some(Sound(Arc::new(Mutex::new(move |samples: &[i16]| device.play(samples)))))
    }

    #[cfg(not(windows))]
    pub fn host() -> Option<Sound> {
        None
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::ptr::{addr_of, null_mut};

    use super::{CHANNELS, FRAME};
    use renegadekernel::SOUND_RATE;

    #[repr(C, packed)]
    struct WaveFormat {
        tag: u16,
        channels: u16,
        rate: u32,
        bytes_per_second: u32,
        frame: u16,
        bits: u16,
        extra: u16,
    }

    #[repr(C)]
    struct WaveHeader {
        data: *mut i16,
        size: u32,
        recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut WaveHeader,
        reserved: usize,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn waveOutOpen(out: *mut *mut c_void, id: u32, f: *const WaveFormat, call: usize, user: usize, how: u32) -> u32;
        fn waveOutPrepareHeader(device: *mut c_void, header: *mut WaveHeader, size: u32) -> u32;
        fn waveOutUnprepareHeader(device: *mut c_void, header: *mut WaveHeader, size: u32) -> u32;
        fn waveOutWrite(device: *mut c_void, header: *mut WaveHeader, size: u32) -> u32;
        fn waveOutReset(device: *mut c_void) -> u32;
        fn waveOutClose(device: *mut c_void) -> u32;
    }

    const DEFAULT_DEVICE: u32 = u32::MAX;
    const DONE: u32 = 1;
    const HEADER_SIZE: u32 = size_of::<WaveHeader>() as u32;
    /// Pieces of sound that can wait, and how many samples each has.
    const PIECES: usize = 32;
    const SAMPLES: usize = 480;
    /// Silence before the first sound, so that small delays are not heard.
    const HEAD_START: usize = 12;

    pub struct Device {
        handle: *mut c_void,
        /// Windows reads both of these while they play, so they are only reached through pointers.
        headers: *mut [WaveHeader; PIECES],
        samples: *mut [[i16; SAMPLES]; PIECES],
        next: usize,
    }

    // SAFETY: waveOut may be called from any thread, and nothing else has the pointers.
    unsafe impl Send for Device {}

    impl Device {
        pub fn open() -> Option<Device> {
            let format = WaveFormat {
                tag: 1,
                channels: CHANNELS,
                rate: SOUND_RATE,
                bytes_per_second: SOUND_RATE * FRAME as u32,
                frame: FRAME,
                bits: 16,
                extra: 0,
            };
            let mut handle = null_mut();
            // SAFETY: both pointers are valid for the call, and no callback is asked for.
            if unsafe { waveOutOpen(&mut handle, DEFAULT_DEVICE, &format, 0, 0, 0) } != 0 {
                return None;
            }
            let samples = Box::into_raw(Box::new([[0; SAMPLES]; PIECES]));
            let headers = Box::into_raw(Box::new(std::array::from_fn(|i| WaveHeader {
                // SAFETY: `i` is inside the array.
                data: unsafe { (*samples)[i].as_mut_ptr() },
                size: (SAMPLES * 2) as u32,
                recorded: 0,
                user: 0,
                flags: 0,
                loops: 0,
                next: null_mut(),
                reserved: 0,
            })));
            let device = Device { handle, headers, samples, next: 0 };
            for i in 0..PIECES {
                // SAFETY: the header and its samples live until the device is closed.
                if unsafe { waveOutPrepareHeader(handle, device.header(i), HEADER_SIZE) } != 0 {
                    return None;
                }
            }
            Some(device)
        }

        fn header(&self, i: usize) -> *mut WaveHeader {
            // SAFETY: `i` is less than `PIECES`.
            unsafe { self.headers.cast::<WaveHeader>().add(i) }
        }

        fn is_free(&self, i: usize) -> bool {
            const QUEUED: u32 = 16;
            // SAFETY: Windows changes the flags from another thread.
            let flags = unsafe { addr_of!((*self.header(i)).flags).read_volatile() };
            flags & QUEUED == 0 || flags & DONE != 0
        }

        /// Plays a piece, or drops it if too many wait.
        pub fn play(&mut self, samples: &[i16]) {
            if (0..PIECES).all(|i| self.is_free(i)) {
                for _ in 0..HEAD_START {
                    self.write(&[]);
                }
            }
            samples.chunks(SAMPLES).for_each(|s| self.write(s));
        }

        fn write(&mut self, samples: &[i16]) {
            let i = self.next;
            if !self.is_free(i) {
                return;
            }
            // SAFETY: Windows is done with this piece, and `samples` is no longer than it.
            unsafe {
                let piece = self.samples.cast::<i16>().add(i * SAMPLES);
                piece.write_bytes(0, SAMPLES);
                piece.copy_from_nonoverlapping(samples.as_ptr(), samples.len());
                waveOutWrite(self.handle, self.header(i), HEADER_SIZE);
            }
            self.next = (i + 1) % PIECES;
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            // SAFETY: after the reset Windows no longer uses the pieces. If it still held one, they are leaked.
            unsafe {
                waveOutReset(self.handle);
                let held = (0..PIECES)
                    .filter(|&i| waveOutUnprepareHeader(self.handle, self.header(i), HEADER_SIZE) != 0)
                    .count();
                waveOutClose(self.handle);
                if held == 0 {
                    drop(Box::from_raw(self.headers));
                    drop(Box::from_raw(self.samples));
                }
            }
        }
    }
}
