// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/web/mod.rs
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


//! Web pages that programs open, drawn by the browser of the system over the picture of the program.

#[cfg(all(windows, target_env = "gnu"))]
mod runtime;
#[cfg(windows)]
mod page;
#[cfg(windows)]
mod touch;

#[cfg(windows)]
pub use page::WebPage;

/// What a page tells the window.
#[derive(Debug)]
pub enum Told {
    Ended(renegadekernel::Ending),
    Fullscreen,
    /// The page is there and can be seen.
    Ready,
    /// It was clicked, and has no more use for the keyboard.
    Unfocused,
    /// A key, by the name that browsers have for it.
    Key(String),
}

/// Where there is no browser that Renegade knows.
#[cfg(not(windows))]
pub struct WebPage;

#[cfg(not(windows))]
impl WebPage {
    pub fn open(
        _: &winit::window::Window,
        _: &renegadekernel::PageWish,
        _: bool,
        _: impl Fn(Told) + Clone + 'static,
    ) -> Result<WebPage, String> {
        Err("web pages can only be shown on Windows so far".into())
    }

    pub fn fit(&self, _: &winit::window::Window) {}

    pub fn press(&self, _: &str) {}

    pub fn show(&self, _: bool) {}

    pub fn take_keys(&self) {}

    pub fn tell(&mut self, _: String, _: String) {}
}

/// The kind of a file, which browsers want to know.
#[cfg_attr(not(windows), allow(dead_code))]
fn kind(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "xhtml" => "application/xhtml+xml",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "xml" => "text/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// A path in an address, in which some letters are written as numbers.
#[cfg_attr(not(windows), allow(dead_code))]
fn path_of(address: &str) -> String {
    let bytes = address.trim_start_matches('/').as_bytes();
    let mut path = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let digits = bytes.get(at + 1..at + 3).and_then(|d| std::str::from_utf8(d).ok());
        match digits.filter(|_| bytes[at] == b'%').and_then(|d| u8::from_str_radix(d, 16).ok()) {
            Some(letter) => {
                path.push(letter);
                at += 3;
            }
            None => {
                path.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&path).into_owned()
}

/// The part of a file that was asked for, as films are read in pieces: the first byte, and the one after the last.
#[cfg_attr(not(windows), allow(dead_code))]
fn part(wanted: &str, size: usize) -> Option<(usize, usize)> {
    let (from, to) = wanted.strip_prefix("bytes=")?.split_once('-')?;
    let (from, to) = match (from.parse::<usize>(), to.parse::<usize>()) {
        (Ok(from), Ok(to)) => (from, to.saturating_add(1).min(size)),
        (Ok(from), Err(_)) if to.is_empty() => (from, size),
        // The end of the file.
        (Err(_), Ok(last)) if from.is_empty() => (size.saturating_sub(last), size),
        _ => return None,
    };
    (from < to).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_become_paths() {
        assert_eq!(path_of("/a%20b/%C3%A4.html"), "a b/ä.html");
        assert_eq!(path_of("/100%/x%2"), "100%/x%2");
        assert_eq!(kind("a/B.PNG"), "image/png");
    }

    #[test]
    fn films_are_read_in_pieces() {
        assert_eq!(part("bytes=0-99", 1000), Some((0, 100)));
        assert_eq!(part("bytes=900-", 1000), Some((900, 1000)));
        assert_eq!(part("bytes=-10", 1000), Some((990, 1000)));
        assert_eq!(part("bytes=5-5000", 1000), Some((5, 1000)));
        assert_eq!((part("bytes=1000-", 1000), part("lines=1-2", 9)), (None, None));
    }
}
