// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/pages.rs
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


//! Web pages that programs open: manuals and notices that came with them, and real ones.

use std::sync::Arc;

use renegadeloader::pages::{Library, Pages};

use super::library::u32_at;

/// Kinds of pages whose answer is a list of entries since some version. What programs say always is one.
const WITH_LIST: [(u32, u32); 2] = [(SHARE, 0x1_0000), (WEB, 0x8_0000)];
const SHARE: u32 = 4;
const WEB: u32 = 5;
const ADDRESS_SIZE: usize = 0x1000;

/// What the program wants to be shown.
#[derive(Clone)]
pub struct PageWish {
    /// A path in `pages`, or an address, each maybe with a question at the end.
    pub address: String,
    /// What it comes from, if it came with the program.
    pub pages: Option<Arc<Pages>>,
    /// Going to an address that starts like this ends the page.
    pub callback: Option<String>,
    has_list: bool,
    /// Which kind of page it is.
    kind: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Ending {
    /// With the button for going back.
    Closed,
    /// The page itself said so.
    Left,
    /// It went to an address that the program waits for.
    Address(String),
}

/// What a program came with.
#[derive(Default)]
pub struct Shelf {
    manual: Option<Arc<Pages>>,
    legal: Option<Arc<Pages>>,
}

impl Shelf {
    pub fn new(library: Library) -> Shelf {
        Shelf { manual: library.manual.map(Arc::new), legal: library.legal.map(Arc::new) }
    }
}

/// Entries have a kind, a size and some bytes.
fn entry(data: &[u8], wanted: u16) -> Option<&[u8]> {
    const HEADER: usize = 8;
    let count = u16::from_le_bytes(data.get(..2)?.try_into().unwrap());
    let mut at = HEADER;
    for _ in 0..count {
        let head = data.get(at..at + HEADER)?;
        let (kind, size) = (u16::from_le_bytes([head[0], head[1]]), u16::from_le_bytes([head[2], head[3]]) as usize);
        let bytes = data.get(at + HEADER..at + HEADER + size)?;
        if kind == wanted {
            return Some(bytes);
        }
        at += HEADER + size;
    }
    None
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// Folders in the middle of a path, without those that go back up. `None` if it leaves the top.
fn clean(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// Whether the answer is a list.
fn has_list(version: u32, data: &[u8]) -> bool {
    WITH_LIST.iter().any(|&(kind, since)| kind == u32_at(data, 4) && version >= since)
}

/// The answer where the page could not even be opened.
pub(super) fn closed(version: u32, data: &[u8]) -> Vec<u8> {
    let (has_list, kind) = (has_list(version, data), u32_at(data, 4));
    answer(&PageWish { address: String::new(), pages: None, callback: None, has_list, kind }, &Ending::Closed)
}

/// Reads what the program wants. `None` if there is no such page.
pub(super) fn read(version: u32, data: &[u8], shelf: &Shelf) -> Result<PageWish, String> {
    const ADDRESS: u16 = 0x01;
    const CALLBACK: u16 = 0x03;
    const DOCUMENT: u16 = 0x06;
    const DOCUMENT_KIND: u16 = 0x07;
    /// What consoles use where a program names nothing.
    const USUAL_CALLBACK: &str = "http://localhost/";
    let kind = u32_at(data, 4);
    let has_list = has_list(version, data);
    let mut wish = PageWish { address: String::new(), pages: None, callback: None, has_list, kind };
    wish.callback = entry(data, CALLBACK).map(text).filter(|c| !c.is_empty());
    if let Some(document) = entry(data, DOCUMENT).map(text) {
        let (path, question) = match document.find(['?', '#']) {
            Some(at) => document.split_at(at),
            None => (&document[..], ""),
        };
        let kind = entry(data, DOCUMENT_KIND).map_or(1, |k| u32_at(k, 0));
        let (pages, folder) = match kind {
            1 => (&shelf.manual, "html-document/"),
            2 => (&shelf.legal, ""),
            _ => (&None, ""),
        };
        let path = clean(path).map(|path| format!("{folder}{path}")).ok_or("a path that leads nowhere")?;
        let pages = pages.as_ref().ok_or(format!("\"{document}\", which did not come with the game's files"))?;
        if !pages.has(&path) {
            return Err(format!("\"{path}\", which is not there"));
        }
        (wish.address, wish.pages) = (format!("{path}{question}"), Some(pages.clone()));
        wish.callback.get_or_insert(USUAL_CALLBACK.into());
        return Ok(wish);
    }
    wish.address = entry(data, ADDRESS).map(text).unwrap_or_default();
    if wish.address.is_empty() { Err("nothing".into()) } else { Ok(wish) }
}

/// What the program gets when the page is closed.
pub(super) fn answer(wish: &PageWish, ending: &Ending) -> Vec<u8> {
    const REASON: u16 = 1;
    const LAST: u16 = 2;
    const LAST_SIZE: u16 = 3;
    const LIST_SIZE: usize = 0x2000;
    const OLD_SIZE: usize = 0x1010;
    let (reason, last) = match ending {
        Ending::Closed => (1u32, ""),
        Ending::Left => (0, ""),
        Ending::Address(address) => (3, &address[..]),
    };
    let last = &last.as_bytes()[..last.len().min(ADDRESS_SIZE - 1)];
    let mut answer = Vec::new();
    if !wish.has_list {
        answer.extend_from_slice(&(reason as u64).to_le_bytes());
        answer.extend_from_slice(last);
        answer.resize(8 + ADDRESS_SIZE, 0);
        answer.extend_from_slice(&(last.len() as u64).to_le_bytes());
        answer.resize(OLD_SIZE, 0);
        return answer;
    }
    let mut address = last.to_vec();
    address.resize(ADDRESS_SIZE, 0);
    let size = (last.len() as u64).to_le_bytes();
    let mut entries = vec![(REASON, reason.to_le_bytes().to_vec())];
    if !last.is_empty() {
        entries.extend([(LAST, address), (LAST_SIZE, size.to_vec())]);
    }
    answer.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    answer.extend_from_slice(&wish.kind.to_le_bytes());
    for (kind, bytes) in entries {
        answer.extend_from_slice(&kind.to_le_bytes());
        answer.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
        answer.extend_from_slice(&[0; 4]);
        answer.extend_from_slice(&bytes);
    }
    answer.resize(LIST_SIZE, 0);
    answer
}

#[cfg(test)]
mod tests {
    use renegadeloader::data::Data;

    use super::*;

    fn list(entries: &[(u16, &[u8])]) -> Vec<u8> {
        let mut data = vec![entries.len() as u8, 0, 0, 0, WEB as u8, 0, 0, 0];
        for (kind, bytes) in entries {
            data.extend_from_slice(&kind.to_le_bytes());
            data.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            data.extend_from_slice(&[0; 4]);
            data.extend_from_slice(bytes);
        }
        data.resize(0x2000, 0);
        data
    }

    #[test]
    fn pages_of_the_program_are_found() {
        let made = Data::made(vec![("html-document/a.htdocs/index.html".into(), b"<p>".to_vec())]);
        let shelf = Shelf { manual: Some(Arc::new(Pages::new(made).unwrap())), legal: None };
        let data = list(&[(7, &[1, 0, 0, 0]), (6, b"a.htdocs/./index.html?page=2\0\0")]);
        let wish = read(0x8_0000, &data, &shelf).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(wish.address, "html-document/a.htdocs/index.html?page=2");
        assert_eq!(wish.callback.as_deref(), Some("http://localhost/"));
        for bad in ["a.htdocs/other.html", "../../main.npdm"] {
            assert!(read(0x8_0000, &list(&[(6, bad.as_bytes())]), &shelf).is_err());
        }
        // The answer is a list of the same form.
        let end = answer(&wish, &Ending::Address("http://localhost/x".into()));
        assert_eq!((entry(&end, 1), entry(&end, 3)), (Some(&[3, 0, 0, 0][..]), Some(&18u64.to_le_bytes()[..])));
        assert_eq!(text(entry(&end, 2).unwrap()), "http://localhost/x");
        assert_eq!(end.len(), 0x2000);
    }

    #[test]
    fn addresses_are_taken_as_they_are() {
        let wish = read(0x8_0000, &list(&[(1, b"https://example.com/\0")]), &Shelf::default());
        assert_eq!(wish.ok().unwrap().address, "https://example.com/");
        let old = read(0x3_0000, &list(&[(1, b"https://example.com/old\0")]), &Shelf::default()).ok().unwrap();
        assert_eq!((&old.address[..], answer(&old, &Ending::Closed).len()), ("https://example.com/old", 0x1010));
        assert!(read(0x8_0000, &list(&[]), &Shelf::default()).is_err());
    }
}
