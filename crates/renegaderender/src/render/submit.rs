// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegaderender/src/render/submit.rs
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

//! The thread that hands work to the host. Commands are recorded by several threads, and somebody has to wait for all of
//! them and give them to the host in the right order. The renderer goes on with the next draws in the meantime.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;

use super::passes::Piece;

/// Something that is done once the host has the commands before it.
pub(super) type After = Box<dyn FnOnce() + Send>;

/// Work that goes to the host together.
#[derive(Default)]
pub(super) struct Package {
    /// What the buffers contain when the commands run.
    pub data: Vec<(wgpu::Buffer, Vec<u8>)>,
    pub pieces: Vec<Piece>,
    pub after: Vec<After>,
    /// Hands on a finished picture.
    pub picture: Option<After>,
}

struct Order {
    package: Package,
    /// Gets the number of the last work that the host has.
    done: Option<Sender<Option<wgpu::SubmissionIndex>>>,
}

pub(super) struct Submitter {
    orders: Option<Sender<Order>>,
    /// Memory that can be used again, as the host has everything that was in it.
    free: Receiver<Vec<u8>>,
    thread: Option<JoinHandle<()>>,
}

impl Submitter {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Submitter {
        let (orders, incoming) = channel::<Order>();
        let (empty, free) = channel();
        let work = move || {
            let mut last = None;
            let mut last_picture = None;
            for Order { package, done } in incoming {
                // Threads that record are asked first, as what the buffers get only counts from the next commands on.
                let commands: Vec<_> = package.pieces.into_iter().filter_map(Piece::get).collect();
                for (buffer, mut data) in package.data {
                    queue.write_buffer(&buffer, 0, &data);
                    data.clear();
                    let _ = empty.send(data);
                }
                if !commands.is_empty() {
                    last = Some(queue.submit(commands));
                }
                package.after.into_iter().for_each(|then| then());
                if let Some(hand_on) = package.picture {
                    // Stays no more than a picture ahead of the GPU.
                    if let Some(before) = std::mem::replace(&mut last_picture, last.clone()) {
                        device.poll(wgpu::Maintain::WaitForSubmissionIndex(before));
                    }
                    hand_on();
                }
                if let Some(done) = done {
                    let _ = done.send(last.clone());
                }
            }
        };
        let thread = std::thread::Builder::new().name("submit".into()).spawn(work).expect("a thread that hands over work");
        Submitter { orders: Some(orders), free, thread: Some(thread) }
    }

    pub fn send(&self, package: Package) {
        self.order(Order { package, done: None });
    }

    fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(order);
        }
    }

    /// Waits until the host has everything that was sent, and returns the number of the last work.
    pub fn catch_up(&self) -> Option<wgpu::SubmissionIndex> {
        let (done, number) = channel();
        self.order(Order { package: Package::default(), done: Some(done) });
        number.recv().ok().flatten()
    }

    /// Memory that is free again.
    pub fn free(&self) -> impl Iterator<Item = Vec<u8>> + '_ {
        self.free.try_iter()
    }
}

impl Drop for Submitter {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
