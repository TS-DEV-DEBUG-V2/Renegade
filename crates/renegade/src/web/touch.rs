// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/web/touch.rs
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

//! The mouse as a finger on web pages, as they are made for a touchscreen: it taps, and drags pages around.

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2CallDevToolsProtocolMethodCompletedHandler as Done;
use windows_core::w;
use wry::{WebView, WebViewExtWindows};

/// The browser has this for trying out pages that are made for phones.
pub fn start(view: &WebView) {
    let browser = view.webview();
    let calls = [
        // The window keeps the keyboard, but the page should mark what is chosen.
        (w!("Emulation.setFocusEmulationEnabled"), w!(r#"{"enabled":true}"#)),
        (w!("Emulation.setTouchEmulationEnabled"), w!(r#"{"enabled":true,"maxTouchPoints":10}"#)),
        (w!("Emulation.setEmitTouchEventsForMouse"), w!(r#"{"enabled":true,"configuration":"mobile"}"#)),
    ];
    for (name, values) in calls {
        // SAFETY: both are texts that stay, and nobody waits for an answer.
        if let Err(error) = unsafe { browser.CallDevToolsProtocolMethod(name, values, None::<&Done>) } {
            renegadelog::debug!(App, "The browser cannot do something for this page: {error}");
        }
    }
}
