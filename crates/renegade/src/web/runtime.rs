// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/web/runtime.rs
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


//! Starts the browser that is part of Windows. The library for this normally needs a file from Microsoft next to the
//! program. Renegade is one file, so it finds the browser itself, which is all that the other file does.

use std::ffi::c_void;
use std::path::PathBuf;

type Wide = *const u16;
type Code = i32;
type Module = *mut c_void;

const NOT_FOUND: Code = 0x8007_0002_u32 as Code;
const NO_MEMORY: Code = 0x8007_000e_u32 as Code;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: Wide) -> Module;
    fn GetProcAddress(module: Module, name: *const u8) -> Option<unsafe extern "system" fn()>;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        root: isize,
        key: Wide,
        name: Wide,
        flags: u32,
        kind: *mut u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut c_void;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A text in the registry, in its part for 32-bit programs, where the browser puts its own.
fn registered(root: isize, key: &str, name: &str) -> Option<String> {
    const TEXT: u32 = 0x2;
    const OF_32_BITS: u32 = 0x2_0000;
    let (key, name) = (wide(key), wide(name));
    let mut text = vec![0u16; 1024];
    let mut size = (text.len() * 2) as u32;
    // SAFETY: both names end with a zero, and `size` is that of `text`.
    let code = unsafe {
        let data = text.as_mut_ptr().cast();
        RegGetValueW(root, key.as_ptr(), name.as_ptr(), TEXT | OF_32_BITS, std::ptr::null_mut(), data, &mut size)
    };
    let end = text.iter().position(|&c| c == 0)?;
    (code == 0 && end > 0).then(|| String::from_utf16_lossy(&text[..end]))
}

/// The folder of the newest browser for programs, if there is one.
fn folder() -> Option<PathBuf> {
    const USER: isize = 0x8000_0001_u32 as i32 as isize;
    const MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const KEY: &str = r"Software\Microsoft\EdgeUpdate\ClientState\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    [MACHINE, USER].iter().find_map(|&root| registered(root, KEY, "EBWebView")).map(PathBuf::from)
}

/// Its version, which is also the name of its folder.
fn version() -> Option<String> {
    Some(folder()?.file_name()?.to_string_lossy().into_owned())
}

/// Whether web pages can be shown at all. Windows 11 always has the browser, and Windows 10 nearly always.
pub fn is_there() -> bool {
    folder().is_some()
}

fn library() -> Option<Module> {
    const PART: &str = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let file = folder()?.join("EBWebView").join(PART).join("EmbeddedBrowserWebView.dll");
    let name = wide(&file.to_string_lossy());
    // SAFETY: the name ends with a zero. The file is part of Windows.
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    (!module.is_null()).then_some(module)
}

/// What the library for web pages calls to start the browser.
///
/// # Safety
/// The texts must end with a zero or be null, and the objects must be what the browser expects.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateCoreWebView2EnvironmentWithOptions(
    _: Wide,
    data: Wide,
    options: *mut c_void,
    handler: *mut c_void,
) -> Code {
    /// Whether another one that runs may be used, which kind of browser it is, and the same as above.
    type Create = unsafe extern "system" fn(bool, i32, Wide, *mut c_void, *mut c_void) -> Code;
    const INSTALLED: i32 = 0;
    let Some(library) = library() else { return NOT_FOUND };
    // SAFETY: the function has had this form in every version, and the caller vouches for the rest.
    unsafe {
        let Some(create) = GetProcAddress(library, c"CreateWebViewEnvironmentWithOptionsInternal".as_ptr().cast()) else {
            return NOT_FOUND;
        };
        let create: Create = std::mem::transmute(create);
        create(true, INSTALLED, data, options, handler)
    }
}

/// The version of the browser, as text that the caller frees.
///
/// # Safety
/// `out` must be a place for an address.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAvailableCoreWebView2BrowserVersionString(_: Wide, out: *mut *mut u16) -> Code {
    let Some(version) = version() else { return NOT_FOUND };
    let text = wide(&version);
    // SAFETY: there is room for the whole text, and the caller vouches for `out`.
    unsafe {
        let copy = CoTaskMemAlloc(text.len() * 2).cast::<u16>();
        if copy.is_null() {
            return NO_MEMORY;
        }
        copy.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *out = copy;
    }
    0
}
