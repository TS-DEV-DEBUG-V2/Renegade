// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/web/page.rs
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


//! One web page over the picture of a program.

use std::borrow::Cow;
use std::sync::Arc;

use renegadekernel::{Ending, PageWish};
use renegadeloader::pages::Pages;
use winit::window::Window;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::http::{header, Request, Response, StatusCode};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

use super::{kind, part, path_of, Told};
use crate::data;

/// Under this name, the browser finds the files of the program.
const SCHEME: &str = "renegade";
const HOST: &str = "http://renegade.localhost/";
/// Pages for consoles are made for this size.
const SIZE: (f64, f64) = (1280.0, 720.0);

pub struct WebPage {
    view: WebView,
    /// Real pages get the whole window, and not only what has the shape of a console's screen.
    is_own: bool,
    /// Whether there is anything to see yet.
    is_ready: bool,
    /// What its corners say.
    corners: (String, String),
    // The browser uses it for as long as the page is there.
    _context: WebContext,
}

type Files = Response<Cow<'static, [u8]>>;

fn answer(pages: &Pages, request: &Request<Vec<u8>>) -> Files {
    let path = path_of(request.uri().path());
    let Some(file) = pages.read(&path) else {
        renegadelog::debug!(App, "The web page wants \"{path}\", which is not there");
        return Response::builder().status(StatusCode::NOT_FOUND).body(Cow::default()).unwrap_or_default();
    };
    let size = file.len();
    let wanted = request.headers().get(header::RANGE).and_then(|r| r.to_str().ok()).and_then(|r| part(r, size));
    let answer = Response::builder().header(header::CONTENT_TYPE, kind(&path)).header(header::ACCEPT_RANGES, "bytes");
    let answer = match wanted {
        Some((from, to)) => answer
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {from}-{}/{size}", to - 1))
            .body(file[from..to].to_vec().into()),
        None => answer.body(file.into()),
    };
    answer.unwrap_or_default()
}

/// Whether a page may go there.
fn is_allowed(address: &str, is_own: bool) -> bool {
    let starts = |with: &[&str]| with.iter().any(|w| address.starts_with(w));
    starts(&["about:blank"]) || if is_own { starts(&[HOST]) } else { starts(&["https://", "http://"]) }
}

impl WebPage {
    /// Real pages are only opened if the program may use the internet.
    pub fn open(
        window: &Window,
        wish: &PageWish,
        has_network: bool,
        tell: impl Fn(Told) + Clone + 'static,
    ) -> Result<WebPage, String> {
        #[cfg(target_env = "gnu")]
        if !super::runtime::is_there() {
            return Err("Windows has no WebView2 on this computer, which shows web pages".into());
        }
        let is_own = wish.pages.is_some();
        if !is_own && !has_network {
            return Err(format!("{} was not opened, as the network is off in the settings", wish.address));
        }
        let address = if is_own { format!("{SCHEME}://localhost/{}", wish.address) } else { wish.address.clone() };
        if !is_own && !is_allowed(&address, false) {
            return Err(format!("{address} is no web page"));
        }
        let mut context = WebContext::new(Some(data::folder().join("web")));
        let callback = wish.callback.clone();
        let (ends, loads, hears) = (tell.clone(), tell.clone(), tell);
        let mut builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(address)
            .with_initialization_script(include_str!("console.js"))
            .with_background_color((255, 255, 255, 255))
            // Until the page is there the window is white, and gamepads only work for a program that has the focus.
            .with_visible(false)
            .with_focused(false)
            .with_on_page_load_handler(move |event, _| {
                if matches!(event, PageLoadEvent::Finished) {
                    loads(Told::Ready);
                }
            })
            .with_autoplay(true)
            .with_hotkeys_zoom(false)
            .with_devtools(false)
            .with_general_autofill_enabled(false)
            .with_clipboard(false)
            .with_bounds(bounds(window, is_own).0)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_navigation_handler(move |to| {
                if callback.as_ref().is_some_and(|c| to.starts_with(c.as_str())) {
                    ends(Told::Ended(Ending::Address(to)));
                    return false;
                }
                let goes = is_allowed(&to, is_own);
                if !goes {
                    renegadelog::info!(App, "The web page wanted to go to \"{to}\", and may not");
                }
                goes
            })
            .with_ipc_handler(move |message| {
                let Ok((what, text)) = serde_json::from_str::<(String, String)>(message.body()) else { return };
                match &what[..] {
                    "close" => hears(Told::Ended(Ending::Closed)),
                    "end" => hears(Told::Ended(Ending::Left)),
                    "fullscreen" => hears(Told::Fullscreen),
                    "unfocused" => hears(Told::Unfocused),
                    "key" => hears(Told::Key(text)),
                    _ => renegadelog::debug!(App, "The web page says {what}: {text}"),
                }
            });
        if let Some(pages) = wish.pages.clone() {
            let pages: Arc<Pages> = pages;
            builder = builder.with_custom_protocol(SCHEME.into(), move |_, request| answer(&pages, &request));
        }
        let view = builder.build_as_child(window).map_err(|e| e.to_string())?;
        super::touch::start(&view);
        let page = WebPage { view, is_own, is_ready: false, corners: Default::default(), _context: context };
        page.fit(window);
        Ok(page)
    }

    /// Follows the size of the window.
    pub fn fit(&self, window: &Window) {
        let (bounds, zoom) = bounds(window, self.is_own);
        let _ = self.view.set_bounds(bounds);
        if self.is_own {
            let _ = self.view.zoom(zoom);
        }
    }

    /// A button of a gamepad, by the name that consoles have for it.
    pub fn press(&self, button: &str) {
        let _ = self.view.evaluate_script(&format!("window.renegade?.({button:?})"));
    }

    pub fn show(&self, is_shown: bool) {
        let _ = self.view.set_visible(is_shown && self.is_ready);
        self.take_keys();
    }

    /// From now on the page is over the picture.
    pub fn ready(&mut self) {
        self.is_ready = true;
        self.corners = Default::default();
    }

    /// The window has the keyboard and the gamepads again.
    pub fn take_keys(&self) {
        let _ = self.view.focus_parent();
    }

    /// What is in the upper corners of the window, as the page lies over it.
    pub fn tell(&mut self, left: String, right: String) {
        let corners = (left, right);
        if self.is_ready && corners != self.corners {
            let _ = self.view.evaluate_script(&format!("window.renegadeTells?.({:?},{:?})", corners.0, corners.1));
            self.corners = corners;
        }
    }
}

impl Drop for WebPage {
    fn drop(&mut self) {
        // The window gets the keys again.
        let _ = self.view.focus_parent();
    }
}

/// Where the page is in the window, and how much larger than it was made for.
fn bounds(window: &Window, is_own: bool) -> (Rect, f64) {
    let size = window.inner_size();
    let (width, height) = (size.width.max(1) as f64, size.height.max(1) as f64);
    let scale = if is_own { (width / SIZE.0).min(height / SIZE.1) } else { 1.0 };
    let (w, h) = if is_own { (SIZE.0 * scale, SIZE.1 * scale) } else { (width, height) };
    let position = PhysicalPosition::new(((width - w) / 2.0) as i32, ((height - h) / 2.0) as i32);
    let rect = Rect { position: position.into(), size: PhysicalSize::new(w.round() as u32, h.round() as u32).into() };
    (rect, scale / window.scale_factor())
}
