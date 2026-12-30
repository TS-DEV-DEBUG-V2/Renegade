// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegademaxwell/src/shader/pair.rs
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

//! Vertex programs that come in two parts. The second one goes on where the first one ends, with its registers and with
//! what it wrote as attributes. Everything that is not an attribute counts for both.

use super::*;

/// Translates both as one shader. Also returns how many bytes the first one has.
pub fn translate_pair(first: &[u8], second: &[u8]) -> Result<(Shader, usize), String> {
    let mut shader = translate_after(Stage::Vertex, first, &Shader { is_first: true, ..Shader::default() })?;
    let size = shader.size;
    shader.is_first = false;
    let mut body = String::new();
    for &at in &shader.between {
        writeln!(body, "var m{at} = {};", if at % 16 == 12 { "0x3f800000u" } else { "0u" }).unwrap();
    }
    // Leaving the first program means leaving a loop. Those that go back have one already.
    let text = shader.body.trim_end();
    if text.contains("loop {") {
        writeln!(body, "{{\n{}\n}}", text.strip_suffix(EXIT).unwrap_or(text)).unwrap();
    } else {
        writeln!(body, "loop {{\n{text}\n{}}}", if text.ends_with(EXIT) { "" } else { "break;\n" }).unwrap();
    }
    shader.body = body.replace(EXIT, "break;");
    Ok((translate_after(Stage::Vertex, second, &shader)?, size))
}

impl Translator<'_> {
    /// The variable for something that a program hands over, to the next stage or to its second part.
    pub(super) fn output(&mut self, at: u32) -> String {
        if self.out.is_first && (GENERIC..GENERIC_END).contains(&at) {
            self.out.between.insert(at);
            return format!("m{at}");
        }
        self.out.writes.insert(at);
        format!("o{at}")
    }
}
