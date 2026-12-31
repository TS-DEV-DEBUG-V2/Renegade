// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shell/report.rs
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

//! Telling others how a game runs: a page of the project with a form, where what Renegade knows is already filled in. It
//! opens in the browser, and nothing is sent before somebody sends it there.

use crate::library::Program;
use crate::processor;
use crate::ui::github;

/// Everything but letters, digits and a few signs, as bytes in an address are written.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The names are those of the fields in `.github/ISSUE_TEMPLATE/compatibility.yml`.
fn address(game: &str, version: &str, computer: &str) -> String {
    let game = format!("{game} {version}");
    let (title, game) = (escape(&format!("[Compatibility] {}", game.trim())), escape(game.trim()));
    let (renegade, computer) = (env!("CARGO_PKG_VERSION"), escape(computer));
    let form = format!("{}/issues/new?template=compatibility.yml", github::PAGE);
    format!("{form}&title={title}&game={game}&renegade={renegade}&computer={computer}")
}

/// What matters about this computer: its system, processor and graphics cards. Nothing about who uses it.
fn computer() -> String {
    let mut parts = vec![if cfg!(windows) { "Windows" } else { "Linux" }.to_string()];
    parts.extend(processor::name());
    let mut cards: Vec<&String> = renegaderender::available().iter().flat_map(|a| &a.1).collect();
    cards.sort();
    cards.dedup();
    parts.extend(cards.into_iter().cloned());
    parts.join(", ")
}

/// The address of the form for a program.
pub fn page(program: &Program) -> String {
    address(&program.name, &program.version, &computer())
}

#[test]
fn a_form_is_filled_in() {
    let page = address("Pokémon & Co", "1.0", "Linux, GTX 1660");
    let (start, rest) = page.split_once('?').unwrap();
    assert_eq!(start, "https://github.com/ts-dev-debug-v2/renegade/issues/new");
    let fields: Vec<_> = rest.split('&').map(|f| f.split_once('=').unwrap()).collect();
    assert_eq!(fields[1], ("title", "%5BCompatibility%5D%20Pok%C3%A9mon%20%26%20Co%201.0"));
    assert_eq!(fields[4], ("computer", "Linux%2C%20GTX%201660"));
    assert!(address("Game", "", "").contains("&game=Game&"), "no space is left behind");
}

#[test]
fn the_form_has_these_fields() {
    let form = include_str!("../../../../../.github/ISSUE_TEMPLATE/compatibility.yml");
    for field in ["game", "renegade", "computer"] {
        assert!(form.contains(&format!("id: {field}\n")) || form.contains(&format!("id: {field}\r\n")), "{field}");
    }
}
