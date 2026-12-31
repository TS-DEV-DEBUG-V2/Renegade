// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/github.rs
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

//! The way to the project's page: the mark of GitHub, drawn from its outline, and the browser that opens it.

use egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Ui};

use super::mark::is_inside;

pub const PAGE: &str = "https://github.com/ts-dev-debug-v2/renegade";

/// The outline in a square of 16 units. After the start each three points are a curve, and the end is an arc of the circle.
const START: (f32, f32) = (8.0, 0.0);
const CURVES: &[[f32; 6]] = &[
    [-4.42, 0.0, -8.0, 3.58, -8.0, 8.0], [0.0, 3.54, 2.29, 6.53, 5.47, 7.59], [0.4, 0.07, 0.55, -0.17, 0.55, -0.38],
    [0.0, -0.19, -0.01, -0.82, -0.01, -1.49], [-2.01, 0.37, -2.53, -0.49, -2.69, -0.94],
    [-0.09, -0.23, -0.48, -0.94, -0.82, -1.13], [-0.28, -0.15, -0.68, -0.52, -0.01, -0.53],
    [0.63, -0.01, 1.08, 0.58, 1.23, 0.82], [0.72, 1.21, 1.87, 0.87, 2.33, 0.66], [0.07, -0.52, 0.28, -0.87, 0.51, -1.07],
    [-1.78, -0.2, -3.64, -0.89, -3.64, -3.95], [0.0, -0.87, 0.31, -1.59, 0.82, -2.15],
    [-0.08, -0.2, -0.36, -1.02, 0.08, -2.12], [0.0, 0.0, 0.67, -0.21, 2.2, 0.82], [0.64, -0.18, 1.32, -0.27, 2.0, -0.27],
    [0.68, 0.0, 1.36, 0.09, 2.0, 0.27], [1.53, -1.04, 2.2, -0.82, 2.2, -0.82], [0.44, 1.1, 0.16, 1.92, 0.08, 2.12],
    [0.51, 0.56, 0.82, 1.27, 0.82, 2.15], [0.0, 3.07, -1.87, 3.75, -3.65, 3.95], [0.29, 0.25, 0.54, 0.73, 0.54, 1.48],
    [0.0, 1.07, -0.01, 1.93, -0.01, 2.2], [0.0, 0.21, 0.15, 0.46, 0.55, 0.38],
];

fn outline() -> Vec<(f32, f32)> {
    const STEPS: usize = 12;
    let mut at = START;
    let mut points = vec![at];
    for &[ax, ay, bx, by, cx, cy] in CURVES {
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let (a, b, c) = (3.0 * t * (1.0 - t) * (1.0 - t), 3.0 * t * t * (1.0 - t), t * t * t);
            points.push((at.0 + a * ax + b * bx + c * cx, at.1 + a * ay + b * by + c * cy));
        }
        at = (at.0 + cx, at.1 + cy);
    }
    // Along the circle, counterclockwise from the lower right to the top.
    const CENTER: f32 = 8.0;
    let from = (at.1 - CENTER).atan2(at.0 - CENTER);
    let to = -std::f32::consts::FRAC_PI_2;
    points.extend((1..STEPS * 4).map(|i| {
        let angle = from + (to - from) * i as f32 / (STEPS * 4) as f32;
        (CENTER + CENTER * angle.cos(), CENTER + CENTER * angle.sin())
    }));
    points
}

/// White with a transparent cat, so that it can be painted in any color.
fn draw(side: usize) -> Vec<u8> {
    const FINE: usize = 4;
    let outline: &'static [(f32, f32)] = outline().leak();
    let mut out = Vec::with_capacity(side * side * 4);
    for i in 0..side * side {
        let (x, y) = (i % side, i / side);
        let at = |v: usize, i: usize| (v as f32 + (i as f32 + 0.5) / FINE as f32) * 16.0 / side as f32;
        let covered = (0..FINE * FINE).filter(|&i| is_inside(outline, at(x, i % FINE), at(y, i / FINE))).count();
        out.extend([255, 255, 255, (covered * 255 / (FINE * FINE)) as u8]);
    }
    out
}

/// Made when it is first shown.
#[derive(Default)]
pub struct Mark(Option<TextureHandle>);

impl Mark {
    pub fn paint(&mut self, ui: &Ui, rect: Rect, color: Color32) {
        let load = |context: &Context| {
            const SIDE: usize = 96;
            let image = ColorImage::from_rgba_unmultiplied([SIDE; 2], &draw(SIDE));
            context.load_texture("github", image, TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)))
        };
        let texture = self.0.get_or_insert_with(|| load(ui.ctx()));
        egui::Image::new((texture.id(), rect.size())).tint(color).paint_at(ui, rect);
    }
}

/// Opens the page in the browser that the host uses for all pages.
pub fn open() -> std::io::Result<()> {
    open_page(PAGE)
}

/// The same for any page. The explorer would take addresses with fields for folders, so something else opens them.
pub fn open_page(address: &str) -> std::io::Result<()> {
    let mut command = std::process::Command::new(if cfg!(windows) { "rundll32" } else { "xdg-open" });
    if cfg!(windows) {
        command.arg("url.dll,FileProtocolHandler");
    }
    command.arg(address).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cat_in_a_circle() {
        let outline: &'static [(f32, f32)] = outline().leak();
        let inside = |x, y| is_inside(outline, x, y);
        // The circle, and the head and body that are cut out of it.
        assert!(inside(1.0, 8.0) && inside(15.0, 8.0) && inside(8.0, 1.0));
        assert!(!inside(8.0, 7.0) && !inside(8.0, 14.0) && !inside(0.5, 0.5) && !inside(15.5, 15.5));
        let last = outline[outline.len() - 1];
        assert!((last.0 - START.0).abs() < 0.5 && last.1 < 0.1, "it closes: {last:?}");
    }
}
