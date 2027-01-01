// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/shaders.rs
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

//! Shows over a game that shaders are being compiled, which is why it may stand still for a moment.

use std::time::Duration;

use egui::{pos2, vec2, Align2, Color32, Context, Margin, Rect, RichText, Sense};
use renegaderender::Building;

use crate::ui::theme::{self, DIM, LINE, PANEL, RED, TEXT};

/// How long something is still new.
const FRESH: Duration = Duration::from_millis(1500);

fn told(b: &Building) -> (String, bool) {
    let is_fresh = b.last.is_some_and(|(at, _)| at.elapsed() < FRESH);
    match (b.waiting, b.last) {
        (0, Some((_, took))) if is_fresh => (format!("Shader compiled in {took:.0} ms"), true),
        (0, _) => (format!("{} shaders ready", b.ready), false),
        (n, _) => (format!("Compiling {n} shader{}", if n == 1 { "" } else { "s" }), true),
    }
}

/// The same for places where only text can be.
pub fn text() -> String {
    told(&renegaderender::building()).0
}

pub fn show(context: &Context, building: Building) {
    let (text, is_busy) = told(&building);
    let lit = context.animate_bool_with_time(egui::Id::new("shaders busy"), is_busy, 0.2);
    // Whether it is over has to be seen even if the game stands still.
    context.request_repaint_after(Duration::from_millis(if is_busy { 50 } else { 250 }));
    let area = egui::Area::new("shaders".into()).anchor(Align2::LEFT_TOP, [14.0, 14.0]).interactable(false);
    area.show(context, |ui| {
        let frame = egui::Frame::new().fill(PANEL.gamma_multiply(0.85)).corner_radius(9).inner_margin(Margin::symmetric(12, 7));
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                if building.waiting == 0 {
                    ui.painter().circle_filled(dot.center(), 4.0, theme::mix(Color32::from_rgb(110, 230, 140), RED, lit));
                } else {
                    // Three small lights that run around.
                    let time = context.input(|i| i.time) as f32 * 5.0;
                    for i in 0..3 {
                        let angle = time - i as f32 * 0.7;
                        let at = dot.center() + vec2(angle.cos(), angle.sin()) * 5.0;
                        ui.painter().circle_filled(at, 2.2, RED.gamma_multiply(1.0 - i as f32 * 0.3));
                    }
                }
                ui.label(RichText::new(text).color(theme::mix(DIM, TEXT, lit)).font(theme::title(15.0)));
                if building.waiting != 0 {
                    let (bar, _) = ui.allocate_exact_size(vec2(90.0, 18.0), Sense::hover());
                    let bar = Rect::from_center_size(bar.center(), vec2(90.0, 5.0));
                    let part = building.ready as f32 / (building.ready + building.waiting) as f32;
                    ui.painter().rect_filled(bar, 2, LINE);
                    ui.painter().rect_filled(Rect::from_min_max(bar.min, pos2(egui::lerp(bar.x_range(), part), bar.bottom())), 2, RED);
                }
            });
        });
    });
}

#[test]
fn tells_what_happens() {
    let now = Some((std::time::Instant::now(), 12.4));
    let of = |ready, waiting, last| told(&Building { ready, waiting, last });
    assert_eq!(of(117, 0, None), ("117 shaders ready".into(), false));
    assert_eq!(of(118, 0, now), ("Shader compiled in 12 ms".into(), true));
    assert_eq!(of(0, 1, None).0, "Compiling 1 shader");
    assert_eq!(of(3, 2, now), ("Compiling 2 shaders".into(), true));
}
