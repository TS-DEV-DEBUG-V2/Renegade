// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadelog/src/look.rs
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

//! How lines look: a tag in the color of its part, and a rail that holds everything together which that part tells.
//!
//! Only signs that the fonts of every console have.

use std::time::Duration;

use crate::{Color, Entry, Level, Part, paint};

const DIM: Color = (105, 108, 125);
const TEXT: Color = (214, 217, 226);
const NUMBER: Color = (255, 190, 92);
const UNIT: Color = (190, 150, 95);
const NAME: Color = (134, 226, 155);
const PATH: Color = (125, 180, 255);
const MODULE: Color = (150, 128, 178);
const DARK: Color = (16, 16, 22);
const RED: Color = (255, 77, 90);
const YELLOW: Color = (255, 204, 64);
const RESET: &str = "\x1b[0m";

/// Columns of the time, the mark of the level and the tag.
const TIME: usize = 10;
const TAG: usize = 9;
/// Everything up to the message.
const BEFORE: usize = TIME + 3 + TAG + 3;
/// Longer messages, such as programs, are only told in full in the file.
const MOST_ROWS: usize = 10;

/// What came before, which later lines are held together with.
pub struct Before {
    pub part: Part,
    pub level: Level,
    pub time: Duration,
}

fn is_loud(level: Level) -> bool {
    level <= Level::Warning
}

fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let rest = format!("{:02}.{:03}", seconds % 60, time.subsec_millis());
    match seconds / 3600 {
        0 => format!("{}:{rest}", seconds / 60),
        hours => format!("{hours}:{:02}:{rest}", seconds / 60 % 60),
    }
}

/// How long after the last line.
fn gap(time: Duration) -> String {
    match time.as_millis() {
        0 => String::new(),
        ms @ 1..1000 => format!("+{ms} ms"),
        ms => format!("+{}.{} s", ms / 1000, ms / 100 % 10),
    }
}

/// Programs may write anything, also what would control the terminal.
fn clean(message: &str) -> String {
    message.trim_end().chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect()
}

/// For files, where every line tells all about itself.
pub fn plain(entry: &Entry) -> String {
    let mark = match entry.level {
        Level::Error => "ERROR",
        Level::Warning => "warn",
        Level::Info => "",
        Level::Debug => "debug",
    };
    let name = format!("{:?}", entry.part).to_uppercase();
    let message = clean(&entry.message).replace('\n', &format!("\n{:28}| ", ""));
    format!("{:>12}  {mark:<5} {name:<7} | {}: {message}", clock(entry.time), entry.module)
}

/// For terminals with that many columns. `in_file` is whether all of it can be read elsewhere.
pub fn colored(entry: &Entry, before: Option<&Before>, width: usize, in_file: bool) -> String {
    let color = part_color(entry.part);
    let together = before.filter(|b| b.part == entry.part && (b.level == entry.level || !is_loud(b.level) && !is_loud(entry.level)));
    let time = together.map_or_else(|| clock(entry.time), |b| gap(entry.time.saturating_sub(b.time)));
    let mut out = String::new();
    paint(&mut out, DIM, &format!("{time:>TIME$}"));
    let (mark, loud) = match entry.level {
        Level::Error => (" ■ ", Some(RED)),
        Level::Warning => (" ▲ ", Some(YELLOW)),
        Level::Info => ("   ", None),
        Level::Debug => (" ○ ", None),
    };
    paint(&mut out, loud.unwrap_or(DIM), mark);
    if together.is_some() {
        out.push_str(&" ".repeat(TAG));
    } else {
        let name = format!("{:?}", entry.part).to_uppercase();
        let (r, g, b) = color;
        out.push_str(&format!("\x1b[1;48;2;{r};{g};{b}m"));
        paint(&mut out, DARK, &format!("{name:^TAG$}"));
        out.push_str(RESET);
    }

    let room = width.saturating_sub(BEFORE + 1).max(24);
    let message = clean(&entry.message);
    // The module takes its place from the first row, or has one of its own where there is not much.
    let mut module = entry.module.to_string() + "  ";
    let mut lines = message.lines();
    let first = lines.next().unwrap_or("");
    let mut rows = if module.len() * 2 < room {
        let mut rows = wrapped(&("x".repeat(module.len()) + first), room);
        // What the first word does not fit next to is only the space that was kept.
        rows[0].drain(..module.len());
        rows
    } else {
        std::iter::once(std::mem::take(&mut module)).chain(wrapped(first, room)).collect()
    };
    let has_own_row = module.is_empty();
    rows.extend(lines.flat_map(|line| wrapped(line, room)));
    let more = rows.len().saturating_sub(MOST_ROWS);
    if more > 1 {
        rows.truncate(MOST_ROWS);
    }
    let rail = |out: &mut String, sign: &str| {
        out.push(' ');
        paint(out, loud.unwrap_or(color), sign);
        out.push(' ');
    };
    let mut in_quotes = false;
    for (i, row) in rows.iter().enumerate() {
        if i != 0 {
            out.push_str(&format!("\n{:1$}", "", BEFORE - 3));
        }
        rail(&mut out, "▌");
        if i == 0 {
            let (path, name) = module.rsplit_once("::").map_or(("", module.as_str()), |(path, name)| (path, name));
            if !path.is_empty() {
                paint(&mut out, DIM, &format!("{path}::"));
            }
            paint(&mut out, MODULE, name);
            if has_own_row {
                paint(&mut out, MODULE, row);
                continue;
            }
        }
        if entry.part == Part::Speed && i == has_own_row as usize {
            gauge(&mut out, row);
        }
        match (loud, entry.level) {
            // What it is about stands out, and the details of it do not.
            (Some(loud), _) => paint(&mut out, if i == has_own_row as usize { loud } else { faded(loud) }, row),
            (_, Level::Debug) => paint(&mut out, DIM, row),
            _ => highlight(&mut out, row, &mut in_quotes),
        }
    }
    if more > 1 {
        out.push_str(&format!("\n{:1$}", "", BEFORE - 3));
        rail(&mut out, "▌");
        let place = if in_file { " in the log file" } else { "" };
        paint(&mut out, DIM, &format!("... {more} more lines{place}"));
    }
    out.push_str(RESET);
    out
}

fn faded((r, g, b): Color) -> Color {
    let half = |c: u8, d: u8| ((c as u16 + d as u16) / 2) as u8;
    (half(r, DIM.0), half(g, DIM.1), half(b, DIM.2))
}

/// Pieces of a line that fit, cut between words where that is possible.
fn wrapped(line: &str, room: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut used = 0;
    for word in line.split_inclusive(' ') {
        let mut rest: Vec<char> = word.chars().collect();
        if used + word.trim_end().chars().count() > room && used != 0 {
            rows.push(String::new());
            used = 0;
        }
        while rest.len() > room && rest[room..].iter().any(|&c| c != ' ') {
            let after = rest.split_off(room);
            rows.last_mut().expect("there is always one").extend(rest);
            rows.push(String::new());
            rest = after;
        }
        used += rest.len();
        rows.last_mut().expect("there is always one").extend(rest);
    }
    rows
}

/// A bar for lines that start with how many pictures there are in a second.
fn gauge(out: &mut String, row: &str) {
    const CELLS: usize = 12;
    let Some(speed) = row.split_once(" FPS").and_then(|(n, _)| n.parse::<f32>().ok()) else { return };
    let part = (speed / 60.0).clamp(0.0, 1.0);
    let full = (part * CELLS as f32).round() as usize;
    let mix = |from: u8, to: u8, at: f32| (from as f32 + (to as f32 - from as f32) * at) as u8;
    let between = |a: Color, b: Color, at: f32| (mix(a.0, b.0, at), mix(a.1, b.1, at), mix(a.2, b.2, at));
    let color = if part < 0.5 { between(RED, YELLOW, part * 2.0) } else { between(YELLOW, NAME, part * 2.0 - 1.0) };
    paint(out, color, &"■".repeat(full));
    paint(out, (58, 60, 74), &"■".repeat(CELLS - full));
    out.push(' ');
}

/// Numbers, names in quotes and paths each have a color.
fn highlight(out: &mut String, row: &str, in_quotes: &mut bool) {
    let mut last_was_number = false;
    for word in row.split_inclusive(' ') {
        let quotes = word.matches('"').count();
        let bare = word.trim_matches(|c: char| "()[],. ".contains(c));
        let number = bare.starts_with(|c: char| c.is_ascii_digit());
        let is_unit = matches!(bare, "ms" | "s" | "FPS" | "MB" | "GB" | "KB" | "Hz" | "kHz" | "%");
        let color = match () {
            _ if *in_quotes || quotes != 0 => NAME,
            _ if number => NUMBER,
            _ if last_was_number && is_unit => UNIT,
            _ if bare.contains(['/', '\\']) && bare.len() > 2 => PATH,
            _ => TEXT,
        };
        paint(out, color, word);
        *in_quotes ^= quotes % 2 == 1;
        last_was_number = number;
    }
}

fn part_color(part: Part) -> Color {
    match part {
        Part::App => (255, 77, 90),
        Part::Loader => (255, 138, 76),
        Part::Cpu => (255, 184, 77),
        Part::Files => (226, 208, 110),
        Part::Sound => (163, 224, 92),
        Part::Speed => (84, 220, 140),
        Part::Gpu => (64, 214, 200),
        Part::Display => (86, 196, 255),
        Part::Service => (104, 154, 255),
        Part::Kernel => (166, 134, 255),
        Part::Input => (216, 128, 250),
        Part::Shader => (255, 116, 200),
        Part::Network => (255, 150, 160),
        Part::Guest => (222, 224, 232),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(level: Level, part: Part, message: &str) -> Entry {
        Entry { time: Duration::from_millis(3_723_004), level, part, module: "renegaderender::render", message: message.into() }
    }

    /// Without the colors.
    fn bare(text: &str) -> String {
        let mut pieces = text.split('\x1b');
        let first = pieces.next().unwrap().to_string();
        pieces.fold(first, |all, piece| all + piece.split_once('m').unwrap().1)
    }

    #[test]
    fn files_tell_everything() {
        assert_eq!(plain(&entry(Level::Info, Part::Gpu, "New target")), " 1:02:03.004        GPU     | renegaderender::render: New target");
        let long = plain(&entry(Level::Error, Part::Shader, &"line\n".repeat(50)));
        assert!(long.starts_with(" 1:02:03.004  ERROR SHADER  | renegaderender::render: line\n") && long.lines().count() == 50);
    }

    #[test]
    fn lines_of_one_part_stay_together() {
        let e = entry(Level::Info, Part::Gpu, "Loading \"Super Haxagon\" in 20 ms");
        let first = colored(&e, None, 120, true);
        assert_eq!(bare(&first), "1:02:03.004      GPU    ▌ renegaderender::render  Loading \"Super Haxagon\" in 20 ms");
        assert!(first.contains("\x1b[38;2;134;226;155mHaxagon\" ") && first.ends_with(RESET));
        let before = Before { part: Part::Gpu, level: Level::Info, time: e.time - Duration::from_millis(12) };
        assert_eq!(bare(&colored(&e, Some(&before), 120, true)).trim_start(), format!("+12 ms{:13}▌ renegaderender::render  {}", "", e.message));
    }

    #[test]
    fn long_messages_are_cut() {
        let text = bare(&colored(&entry(Level::Error, Part::Shader, &"let a = 1;\n".repeat(400)), None, 80, true));
        assert_eq!(text.lines().count(), MOST_ROWS + 1);
        assert!(text.ends_with("... 390 more lines in the log file"));
        let text = bare(&colored(&entry(Level::Info, Part::App, &"many words ".repeat(40)), None, 60, true));
        assert!(text.lines().all(|l| l.trim_end().chars().count() <= 60), "{text}");
        assert_eq!(wrapped(&"x".repeat(25), 10).len(), 3);
    }

    #[test]
    fn speed_has_a_gauge() {
        let text = |speed| bare(&colored(&entry(Level::Info, Part::Speed, speed), None, 120, true));
        assert!(text("30.0 FPS").contains("render  ■■■■■■■■■■■■ 30.0 FPS") && !text("Ran for 0:10").contains('■'));
    }

    #[test]
    fn programs_cannot_control_the_terminal() {
        let e = entry(Level::Info, Part::Guest, "\x1b[2Jhi\x07");
        assert!(!plain(&e).contains(['\x1b', '\x07']) && !colored(&e, None, 80, true).contains("\x1b[2J"));
    }
}
