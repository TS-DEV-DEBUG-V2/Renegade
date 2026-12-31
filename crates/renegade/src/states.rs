// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/states.rs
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

//! The moment of a program that the user can go back to. There is one, and it is gone when the program ends.

use renegadekernel::{NoState, Process, SavedState};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Save,
    Load,
}

#[derive(Default)]
pub struct Slot(Option<SavedState>);

impl Slot {
    /// Another program runs now.
    pub fn forget(&mut self) {
        self.0 = None;
    }

    /// Does it, and says how that went. The program must not run now.
    pub fn take(&mut self, step: Step, process: &mut Process) -> String {
        let done = match (step, &self.0) {
            (Step::Save, _) => {
                // There is hardly room for two of them.
                self.0 = None;
                process.save_state().map(|state| {
                    let size = state.size() >> 20;
                    self.0 = Some(state);
                    format!("Saved this moment ({size} MB). It stays until the game closes")
                })
            }
            (Step::Load, Some(state)) => process.load_state(state).map(|()| "Back at the saved moment".into()),
            (Step::Load, None) => return "There is no saved moment yet".into(),
        };
        let told = done.unwrap_or_else(|why| {
            let why = match why {
                NoState::Ended => "the game has ended",
                NoState::Busy => "the graphics card is not done",
                NoState::Typing => "the game waits for a text",
            };
            format!("That does not work now: {why}")
        });
        renegadelog::info!(App, "{told}");
        told
    }
}

/// `save@5` or `load@8`, the number being the second.
pub fn step(text: &str) -> Option<(Step, &str)> {
    let (name, at) = text.split_once('@')?;
    match name {
        "save" => Some((Step::Save, at)),
        "load" => Some((Step::Load, at)),
        _ => None,
    }
}

#[test]
fn steps_have_names() {
    assert_eq!(step("save@5"), Some((Step::Save, "5")));
    assert_eq!(step("load@8.5"), Some((Step::Load, "8.5")));
    assert_eq!((step("load"), step("keep@3")), (None, None));
}
