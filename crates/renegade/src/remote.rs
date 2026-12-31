// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/remote.rs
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

//! Input for runs without a window: buttons, sticks and touches at a time, or from a file that grows while the program
//! runs, for testing by hand or with other tools.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use renegadekernel::{button, Controller, Touch, SCREEN};

/// How long a press lasts.
const PRESS_TIME: Duration = Duration::from_millis(150);

pub enum Command {
    Press(Controller),
    /// Saves a picture with this name.
    Picture(PathBuf),
    Quit,
}

/// Lines of a file, each run when it is read: a press, `picture <file.png>` or `quit`.
pub struct Remote {
    file: PathBuf,
    read: usize,
    checked: Duration,
}

/// What `A`, `STICK-LEFT` or `640,360` press, the last being a place on the touchscreen.
pub fn press(name: &str) -> Result<Controller, Box<dyn Error>> {
    const FULL: i32 = 32767;
    let mut controller = Controller::default();
    if let Some((x, y)) = name.split_once(',') {
        let (x, y) = (x.trim().parse::<u32>()?, y.trim().parse::<u32>()?);
        controller.touches[0] = Some(Touch { finger: 0, x: x.min(SCREEN.0 - 1), y: y.min(SCREEN.1 - 1) });
        return Ok(controller);
    }
    controller.buttons = match name.to_uppercase().as_str() {
        "A" => button::A,
        "B" => button::B,
        "X" => button::X,
        "Y" => button::Y,
        "L" => button::L,
        "R" => button::R,
        "ZL" => button::ZL,
        "ZR" => button::ZR,
        "PLUS" => button::PLUS,
        "MINUS" => button::MINUS,
        "LEFT" => button::LEFT,
        "UP" => button::UP,
        "RIGHT" => button::RIGHT,
        "DOWN" => button::DOWN,
        stick => {
            // The right stick, which mostly turns the camera, has an R in front.
            let (side, stick) = match stick.strip_prefix("RSTICK-") {
                Some(way) => (&mut controller.right, way),
                None => (&mut controller.left, stick.strip_prefix("STICK-").unwrap_or_default()),
            };
            *side = match stick {
                "LEFT" => (-FULL, 0),
                "RIGHT" => (FULL, 0),
                "UP" => (0, FULL),
                "DOWN" => (0, -FULL),
                _ => return Err(format!("there is no button {name:?}").into()),
            };
            0
        }
    };
    Ok(controller)
}

/// Everything that is held at `now`, of presses with the time when they start.
pub fn held(presses: &[(Duration, Controller)], now: Duration) -> Controller {
    let mut all = Controller::default();
    for (_, press) in presses.iter().filter(|(at, _)| (*at..*at + PRESS_TIME).contains(&now)) {
        all.buttons |= press.buttons;
        if press.left != (0, 0) {
            all.left = press.left;
        }
        if press.right != (0, 0) {
            all.right = press.right;
        }
        if press.touches[0].is_some() {
            all.touches = press.touches;
        }
    }
    all
}

impl Remote {
    pub fn new(file: PathBuf) -> Remote {
        Remote { file, read: 0, checked: Duration::ZERO }
    }

    /// What is new in the file.
    pub fn read(&mut self, now: Duration) -> Vec<Command> {
        const EVERY: Duration = Duration::from_millis(50);
        if now < self.checked + EVERY {
            return Vec::new();
        }
        self.checked = now;
        let text = std::fs::read_to_string(&self.file).unwrap_or_default();
        // The last line may not be complete yet.
        let new = text.get(self.read..).and_then(|t| t.get(..t.rfind('\n')? + 1)).unwrap_or("");
        self.read += new.len();
        let mut commands = Vec::new();
        for line in new.lines().map(str::trim).filter(|l| !l.is_empty()) {
            commands.push(match line.split_once(' ') {
                _ if line == "quit" => Command::Quit,
                Some(("view", name)) => {
                    renegaderender::set_view(crate::views::named(name).unwrap_or_default());
                    continue;
                }
                Some(("picture", file)) => Command::Picture(PathBuf::from(file)),
                _ => match press(line) {
                    Ok(controller) => Command::Press(controller),
                    Err(error) => {
                        renegadelog::warn!(App, "{}: {error}", self.file.display());
                        continue;
                    }
                },
            });
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_have_names_and_places() {
        assert_eq!(press("a").unwrap().buttons, button::A);
        assert_eq!(press("STICK-UP").unwrap().left, (0, 32767));
        assert_eq!(press("RSTICK-LEFT").unwrap().right, (-32767, 0));
        assert_eq!(press("RSTICK-LEFT").unwrap().left, (0, 0));
        let touch = press("640, 9999").unwrap().touches[0].unwrap();
        assert_eq!((touch.x, touch.y), (640, 719));
        assert!(press("Q").is_err() && press("1,b").is_err());
    }

    #[test]
    fn presses_end() {
        let presses = [(Duration::from_secs(1), press("A").unwrap()), (Duration::from_secs(1), press("STICK-LEFT").unwrap())];
        let now = held(&presses, Duration::from_millis(1100));
        assert_eq!((now.buttons, now.left), (button::A, (-32767, 0)));
        assert_eq!(held(&presses, Duration::from_millis(1200)).buttons, 0);
    }
}
