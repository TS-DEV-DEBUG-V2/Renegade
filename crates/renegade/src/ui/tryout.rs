// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/tryout.rs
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

//! Trying out what a gamepad can do besides buttons: its motors, and how it is turned.

use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui};
use renegadekernel::Motion;

use crate::ui::theme::{self, DIM, LINE, RED, TEXT};

/// The gamepad as it is held, worked out from its sensors.
#[derive(Default)]
pub struct Posture {
    /// Turns around the axes to the right, to the far side, and up, as in [`Motion::Posture`].
    turns: [f32; 3],
    is_shaken: bool,
    has_sensors: bool,
    last: Option<std::time::Instant>,
}

impl Posture {
    fn follow(&mut self, motion: Motion) {
        let now = std::time::Instant::now();
        let passed = self.last.replace(now).map_or(0.0, |l| now.duration_since(l).as_secs_f32().min(0.1));
        match motion {
            Motion::Posture { turns, is_shaken } => {
                self.has_sensors = false;
                (self.turns, self.is_shaken) = (turns, is_shaken);
            }
            Motion::Sensors { acceleration: [x, y, z], speed } => {
                self.has_sensors = true;
                const TURN: f32 = std::f32::consts::TAU;
                let pull = (x * x + y * y + z * z).sqrt();
                self.is_shaken = (pull - 1.0).abs() > 0.6;
                // Gravity says where down is. Nothing but its speed is known about the third direction, which goes back slowly.
                let down = [y.atan2(x.hypot(z)) / TURN, -x.atan2(-z) / TURN];
                let follow = (passed * 12.0).min(1.0);
                self.turns[0] += (-down[0] - self.turns[0]) * follow;
                self.turns[1] += (-down[1] - self.turns[1]) * follow;
                self.turns[2] = (self.turns[2] + speed[2] * passed) * (1.0 - passed * 0.4);
            }
        }
    }
}

/// Where a point of the console is on the picture of it.
fn project(point: [f32; 3], turns: [f32; 3], middle: Pos2, scale: f32) -> Pos2 {
    let [a, b, c] = turns.map(|t| t * std::f32::consts::TAU);
    let [x, y, z] = point;
    let (y, z) = (y * a.cos() - z * a.sin(), y * a.sin() + z * a.cos());
    let (x, z) = (x * b.cos() + z * b.sin(), z * b.cos() - x * b.sin());
    let (x, y) = (x * c.cos() - y * c.sin(), x * c.sin() + y * c.cos());
    // From above and in front of it.
    const LOOK: f32 = 0.7;
    let (up, far) = (y * LOOK + z * (1.0 - LOOK * LOOK).sqrt(), y * (1.0 - LOOK * LOOK).sqrt() - z * LOOK);
    let near = 5.0 / (5.0 + far);
    middle + vec2(x, -up) * scale * near
}

/// Shows both. Returns how strongly the heavy and the light motor should shake, if somebody wants to feel them.
pub fn show(ui: &mut Ui, posture: &mut Posture, motion: Motion) -> Option<[f32; 2]> {
    const HEIGHT: f32 = 164.0;
    posture.follow(motion);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 12, Color32::from_black_alpha(70));
    painter.rect_stroke(rect, 12, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let (left, right) = rect.split_left_right_at_fraction(0.52);

    painter.text(left.left_top() + vec2(14.0, 10.0), Align2::LEFT_TOP, "Motion", theme::text(15.0), TEXT);
    let shift = if posture.is_shaken { (ui.input(|i| i.time) as f32 * 60.0).sin() * 5.0 } else { 0.0 };
    let middle = left.center() + vec2(shift, 4.0);
    let at = |x: f32, y: f32, z: f32| project([x, y, z], posture.turns, middle, left.width() * 0.3);
    let plate = |w: f32, h: f32, z: f32| vec![at(-w, -h, z), at(w, -h, z), at(w, h, z), at(-w, h, z)];
    let thin = Stroke::new(1.5, LINE);
    painter.add(Shape::convex_polygon(plate(1.0, 0.42, -0.06), Color32::from_rgb(24, 21, 28), thin));
    painter.add(Shape::convex_polygon(plate(1.0, 0.42, 0.06), theme::mix(Color32::from_rgb(52, 47, 60), RED, 0.25), thin));
    painter.add(Shape::convex_polygon(plate(0.68, 0.36, 0.065), Color32::from_rgb(12, 11, 15), Stroke::NONE));
    for (x, y) in [(-0.84, 0.18), (0.84, -0.12)] {
        painter.circle_filled(at(x, y, 0.1), 5.0, TEXT);
    }
    let [pitch, roll, yaw] = posture.turns.map(|t| (t * 360.0).round() as i32);
    let from = if posture.has_sensors { "Sensors" } else { "Keys or sticks" };
    let text = format!("{from}: {pitch}°, {roll}°, {yaw}°");
    painter.text(left.left_bottom() + vec2(14.0, -9.0), Align2::LEFT_BOTTOM, text, theme::text(12.5), DIM);

    painter.text(right.left_top() + vec2(8.0, 10.0), Align2::LEFT_TOP, "Vibration", theme::text(15.0), TEXT);
    let mut wanted = None;
    let place = Rect::from_min_max(right.min + vec2(8.0, 38.0), right.max - vec2(12.0, 30.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (names, strengths) in [(["Heavy", "Light"], [[1.0, 0.0], [0.0, 1.0]]), (["Both", "Soft"], [[1.0, 1.0], [0.3, 0.3]])] {
            ui.horizontal(|ui| {
                let width = (place.width() - 6.0) / 2.0;
                for (name, strength) in names.into_iter().zip(strengths) {
                    let (_, response) = ui.allocate_exact_size(vec2(width, 42.0), Sense::click());
                    let rect = theme::paint_button(ui, &response, theme::PLAIN);
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, theme::text(15.0), TEXT);
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
                    if response.clicked() {
                        wanted = Some(strength);
                    }
                }
            });
        }
    });
    // What was put into it does not end where it does.
    ui.advance_cursor_after_rect(rect);
    let at = pos2(right.left() + 8.0, right.bottom() - 9.0);
    painter.text(at, Align2::LEFT_BOTTOM, "Or hold both triggers", theme::text(12.5), DIM);
    // Sensors tell something new all the time.
    if posture.has_sensors || posture.is_shaken {
        ui.ctx().request_repaint();
    }
    wanted
}

#[test]
fn sensors_say_where_down_is() {
    let mut posture = Posture::default();
    let lies = Motion::Sensors { acceleration: [0.0, 0.0, -1.0], speed: [0.0; 3] };
    for _ in 0..20 {
        posture.follow(lies);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(posture.turns.iter().all(|t| t.abs() < 0.01) && posture.has_sensors && !posture.is_shaken);
    // On its right edge.
    let tilted = Motion::Sensors { acceleration: [1.0, 0.0, 0.0], speed: [0.0; 3] };
    for _ in 0..200 {
        posture.follow(tilted);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!((posture.turns[1] - 0.25).abs() < 0.02 && posture.turns[0].abs() < 0.02, "{:?}", posture.turns);
    // The right side then is below the left one.
    let point = |x| project([x, 0.0, 0.0], posture.turns, Pos2::ZERO, 1.0).y;
    assert!(point(1.0) > point(-1.0));
}
