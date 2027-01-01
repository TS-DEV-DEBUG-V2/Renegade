// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/notices.rs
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


//! What consoles tell in a corner while a program goes on: who plays, and that a picture was kept. One after the other.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, Rect, Stroke, StrokeKind};
use egui::{TextureHandle, TextureOptions};

use super::theme::{self, DIM, LINE, PANEL, TEXT};

const TIME: Duration = Duration::from_millis(3400);
const SLIDE: f32 = 0.32;
const HEIGHT: f32 = 68.0;

pub struct Notice {
    pub title: String,
    pub text: String,
    pub picture: Option<ColorImage>,
    /// Pictures of people are round.
    pub is_round: bool,
}

struct Shown {
    notice: Notice,
    texture: Option<TextureHandle>,
    since: Instant,
}

#[derive(Default)]
pub struct Notices {
    waiting: VecDeque<Notice>,
    shown: Option<Shown>,
}

impl Notices {
    pub fn tell(&mut self, notice: Notice) {
        // Nobody wants to read what happened a minute ago.
        const MOST: usize = 6;
        self.waiting.truncate(MOST - 1);
        self.waiting.push_back(notice);
    }

    pub fn is_there(&self) -> bool {
        self.shown.is_some() || !self.waiting.is_empty()
    }

    pub fn show(&mut self, context: &Context) {
        self.shown.take_if(|s| s.since.elapsed() > TIME);
        if self.shown.is_none() {
            let Some(mut notice) = self.waiting.pop_front() else { return };
            let picture = notice.picture.take();
            let texture = picture.map(|p| context.load_texture("notice", p, TextureOptions::LINEAR));
            self.shown = Some(Shown { notice, texture, since: Instant::now() });
        }
        let Some(Shown { notice, texture, since }) = &self.shown else { return };
        let passed = since.elapsed();
        let left = TIME.saturating_sub(passed).as_secs_f32();
        let here = theme::ease_out(passed.as_secs_f32() / SLIDE) * theme::ease_out(left / SLIDE);
        // Only what moves is drawn all the time.
        if here < 1.0 {
            context.request_repaint();
        } else {
            context.request_repaint_after(Duration::from_secs_f32((left - SLIDE).max(0.0)));
        }
        let painter = context.layer_painter(egui::LayerId::new(egui::Order::Tooltip, "notices".into()));
        let title = painter.layout_no_wrap(notice.title.clone(), theme::title(17.0), TEXT);
        let text = painter.layout_no_wrap(notice.text.clone(), theme::text(13.5), DIM);
        let picture = texture.as_ref().map_or(vec2(0.0, 0.0), |t| {
            let size = t.size_vec2();
            vec2(size.x / size.y.max(1.0) * 46.0, 46.0)
        });
        let gap = if picture.x > 0.0 { 12.0 } else { 6.0 };
        let width = 12.0 + picture.x + gap + title.size().x.max(text.size().x) + 22.0;
        let rect = Rect::from_min_size(pos2(22.0 - (width + 40.0) * (1.0 - here), 22.0), vec2(width, HEIGHT));
        painter.rect_filled(rect, 16, PANEL.gamma_multiply(0.96));
        painter.rect_stroke(rect, 16, Stroke::new(1.0, LINE), StrokeKind::Inside);
        if let Some(texture) = texture {
            let at = Rect::from_min_size(pos2(rect.left() + 12.0, rect.center().y - picture.y / 2.0), picture);
            let radius = CornerRadius::same(if notice.is_round { 23 } else { 6 });
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.add(egui::epaint::RectShape::filled(at, radius, Color32::WHITE).with_texture(texture.id(), whole));
        }
        let x = rect.left() + 12.0 + picture.x + gap;
        if notice.text.is_empty() {
            painter.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, &notice.title, theme::title(17.0), TEXT);
        } else {
            painter.galley(pos2(x, rect.top() + 13.0), title, TEXT);
            painter.galley(pos2(x, rect.top() + 36.0), text, DIM);
        }
    }
}
