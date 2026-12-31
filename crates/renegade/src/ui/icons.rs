// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/icons.rs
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

//! Small pictures for buttons, drawn with lines so that they are sharp at every size.

use std::f32::consts::TAU;

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    /// Four tiles.
    All,
    /// A picture with a hill and the sun.
    Pictures,
    /// A folder with a plus.
    AddFolder,
    Gamepad,
    Settings,
    /// Four corners.
    Fullscreen,
    Power,
}

/// Paints it into a square.
pub fn paint(painter: &Painter, icon: Icon, rect: Rect, color: Color32) {
    let (center, unit) = (rect.center(), rect.width() / 24.0);
    // Places are counted from the middle, in parts of 24.
    let at = |x: f32, y: f32| center + vec2(x, y) * unit;
    let line = Stroke::new(2.0 * unit, color);
    let area = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at(x, y), vec2(w, h) * unit);
    let round = |size: f32| CornerRadius::same((size * unit).round() as u8);
    let path = |points: Vec<Pos2>| painter.add(Shape::line(points, line));
    match icon {
        Icon::All => {
            for (x, y) in [(-9.0, -9.0), (1.5, -9.0), (-9.0, 1.5), (1.5, 1.5)] {
                painter.rect_filled(area(x, y, 7.5, 7.5), round(2.0), color);
            }
        }
        Icon::Pictures => {
            painter.rect_stroke(area(-10.0, -8.0, 20.0, 16.0), round(3.0), line, StrokeKind::Middle);
            painter.circle_filled(at(-4.5, -3.0), 1.9 * unit, color);
            path(vec![at(-8.5, 5.5), at(-3.0, 1.0), at(0.0, 3.5), at(4.0, -2.0), at(8.5, 3.0)]);
        }
        Icon::AddFolder => {
            path(vec![
                at(2.0, 8.0), at(-10.0, 8.0), at(-10.0, -7.5), at(-3.5, -7.5), at(-1.0, -4.5), at(10.0, -4.5), at(10.0, 0.0),
            ]);
            path(vec![at(3.5, 5.5), at(10.5, 5.5)]);
            path(vec![at(7.0, 2.0), at(7.0, 9.0)]);
        }
        Icon::Gamepad => {
            painter.rect_stroke(area(-11.0, -6.5, 22.0, 13.0), round(6.0), line, StrokeKind::Middle);
            path(vec![at(-8.0, 0.0), at(-3.0, 0.0)]);
            path(vec![at(-5.5, -2.5), at(-5.5, 2.5)]);
            painter.circle_filled(at(4.0, 1.6), 1.5 * unit, color);
            painter.circle_filled(at(7.2, -1.6), 1.5 * unit, color);
        }
        Icon::Settings => {
            const TEETH: usize = 8;
            for i in 0..TEETH {
                let way = egui::Vec2::angled(i as f32 / TEETH as f32 * TAU) * unit;
                painter.line_segment([center + way * 6.5, center + way * 10.0], Stroke::new(3.6 * unit, color));
            }
            painter.circle_stroke(center, 5.6 * unit, Stroke::new(3.4 * unit, color));
        }
        Icon::Fullscreen => {
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                path(vec![at(x * 8.5, y * 3.0), at(x * 8.5, y * 8.5), at(x * 3.0, y * 8.5)]);
            }
        }
        Icon::Power => {
            // A circle that is open at the top.
            let part = |i: usize| -TAU / 4.0 + 0.62 + (TAU - 1.24) * i as f32 / 28.0;
            path((0..=28).map(|i| center + egui::Vec2::angled(part(i)) * 8.5 * unit).collect());
            path(vec![at(0.0, -10.0), at(0.0, -1.5)]);
        }
    }
}

/// A gamepad for a line of text, with its right end where `right` says. Returns where it starts.
pub fn small_gamepad(painter: &Painter, right: Pos2, color: Color32) -> f32 {
    let rect = Rect::from_center_size(pos2(right.x - 10.0, right.y), vec2(20.0, 20.0));
    paint(painter, Icon::Gamepad, rect, color);
    rect.left()
}
