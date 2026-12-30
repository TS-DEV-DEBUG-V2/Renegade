// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/banner.rs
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

//! What shows first in the terminal.

use std::fmt::Write;
use std::io::IsTerminal;

use renegadelog::{has_colors, paint, width};

const NAME: &str = include_str!("art/name.txt");
const LOGO: &str = include_str!("art/logo.txt");
const GAP: usize = 4;

pub fn print(engine: &str) {
    // What was there before can still be scrolled back to.
    const CLEAR: &str = "\x1b[2J\x1b[H";
    if std::io::stderr().is_terminal() && has_colors() {
        eprint!("{CLEAR}");
    }
    let colors = has_colors();
    let facts = [&format!("Renegade {}", env!("CARGO_PKG_VERSION")), "Nintendo Switch emulator", engine, "WebGPU"];
    eprintln!("\n{}\n\n{}\n", art(width(), colors), tags(&facts, colors));
}

/// Facts next to each other, each on a darker red.
fn tags(facts: &[&str], colors: bool) -> String {
    if !colors {
        return format!(" {}", facts.join("  |  "));
    }
    let mut out = " ".to_string();
    for (i, fact) in facts.iter().enumerate() {
        let shade = 1.0 - i as f32 * 0.22;
        let [r, g, b] = [225.0, 45.0, 60.0].map(|c: f32| (c * shade) as u8);
        write!(out, "\x1b[1;48;2;{r};{g};{b}m").expect("strings take everything");
        paint(&mut out, (255, 240, 240), &format!("  {fact}  "));
    }
    out + "\x1b[0m"
}

fn color_line(text: &str, color: (u8, u8, u8), colors: bool) -> String {
    let mut out = " ".to_string();
    if colors {
        paint(&mut out, color, text);
        out.push_str("\x1b[0m");
    } else {
        out.push_str(text);
    }
    out
}

/// The name with the logo next to it, or only what fits. Red, and darker further down.
fn art(width: usize, colors: bool) -> String {
    let columns = |text: &str| text.lines().map(|l| l.trim_end().chars().count()).max().unwrap_or(0);
    let (name, logo) = (columns(NAME), columns(LOGO));
    let (left, right) = match width {
        _ if width > name + GAP + logo => (NAME, LOGO),
        _ if width > name => (NAME, ""),
        _ => ("", LOGO),
    };
    let count = left.lines().count().max(right.lines().count());
    // The logo stands at the bottom, where most of the name is.
    let above = count - right.lines().count();
    let lines = (0..count).map(|i| {
        let mut line = left.lines().nth(i).unwrap_or("").trim_end().to_string();
        if let Some(logo) = i.checked_sub(above).and_then(|i| right.lines().nth(i)) {
            if !left.is_empty() {
                line.push_str(&" ".repeat(name + GAP - line.chars().count()));
            }
            line.push_str(logo.trim_end());
        }
        let down = i as f32 / (count - 1) as f32;
        let mix = |from: f32, to: f32| (from + (to - from) * down) as u8;
        color_line(&line, (mix(255.0, 170.0), mix(75.0, 0.0), mix(75.0, 25.0)), colors)
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_the_terminal() {
        // As tall as the last letter of the name.
        assert_eq!(LOGO.lines().count(), NAME.lines().count() - 2);
        for width in [40, 80, 100, 120, 200] {
            assert!(art(width, false).lines().all(|l| l.chars().count() <= width), "{width}");
        }
        let both = art(120, false);
        assert!(both.lines().count() == 12 && both.lines().last().is_some_and(|l| l.ends_with("▀▀▀▀▀▀▀  ▀▀▀▀▀▀▀")));
        assert!(tags(&["a", "b"], true).ends_with("  b  \x1b[0m") && tags(&["a", "b"], false) == " a  |  b");
        assert!(art(120, true).contains("\x1b[38;2;255;75;75m"));
    }
}
