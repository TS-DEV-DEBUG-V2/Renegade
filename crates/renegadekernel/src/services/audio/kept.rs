// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/audio/kept.rs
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

//! The state of all sound, for `crate::states`. Programs are told how much of each voice was played, and give back as many
//! buffers. After going back in time that has to be what it was, or they give back more than they have.

use super::*;

/// Everything that made sound at some time.
pub(crate) struct Kept {
    outputs: Vec<(Rc<RefCell<Output>>, Output)>,
    renderers: Vec<(Rc<RefCell<Renderer>>, Renderer)>,
}

/// Those that still exist, with what they are now.
fn keep<T: Clone>(all: &[Weak<RefCell<T>>]) -> Vec<(Rc<RefCell<T>>, T)> {
    let now = |one: Rc<RefCell<T>>| {
        let state = one.borrow().clone();
        (one, state)
    };
    all.iter().filter_map(Weak::upgrade).map(now).collect()
}

fn go_back<T: Clone>(to: &[(Rc<RefCell<T>>, T)]) -> Vec<Weak<RefCell<T>>> {
    let back = |(one, state): &(Rc<RefCell<T>>, T)| {
        one.replace(state.clone());
        Rc::downgrade(one)
    };
    to.iter().map(back).collect()
}

impl Audio {
    pub(crate) fn keep(&self) -> Kept {
        Kept { outputs: keep(&self.outputs), renderers: keep(&self.renderers) }
    }

    /// Sound goes on from now, not from when it was then.
    pub(crate) fn go_back(&mut self, to: &Kept) {
        self.outputs = go_back(&to.outputs);
        self.renderers = go_back(&to.renderers);
        let is_any = !self.outputs.is_empty() || !self.renderers.is_empty();
        self.next = is_any.then(|| self.next.unwrap_or_else(Instant::now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_goes_back() {
        let queued = |tag| Queued { tag, at: 0, frames: STEP, played: 0 };
        let output = Output {
            rate: RATE,
            channels: 2,
            state: STARTED,
            volume: 1.0,
            event: Object::Event(0),
            queued: [queued(1), queued(2), queued(3)].into(),
            released: VecDeque::new(),
            played: 0,
            resampler: Resampler::default(),
        };
        let (output, mem) = (Rc::new(RefCell::new(output)), Memory::new());
        let mut audio = Audio { outputs: vec![Rc::downgrade(&output)], ..Default::default() };
        output.borrow_mut().play(&mem);
        let state = |o: &Rc<RefCell<Output>>| (o.borrow().queued.len(), o.borrow().released.clone(), o.borrow().played);
        let (then, kept) = (state(&output), audio.keep());

        output.borrow_mut().play(&mem);
        assert_ne!(state(&output), then);
        audio.outputs.clear();
        audio.go_back(&kept);
        assert_eq!(state(&output), then);
        assert!(audio.next.is_some() && audio.outputs.len() == 1);
        // The state can be used again.
        output.borrow_mut().play(&mem);
        audio.go_back(&kept);
        assert_eq!(state(&output), then);
    }
}
