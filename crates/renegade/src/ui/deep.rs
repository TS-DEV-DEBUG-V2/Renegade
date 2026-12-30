// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/deep.rs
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

//! Buttons with depth: each one is a block that stands on the page. It rises towards the pointer, sinks into the page
//! when it is pressed, and springs back.

use egui::{lerp, pos2, vec2, Color32, Id, Mesh, Painter, Pos2, Rect, Response, Shadow, Stroke, StrokeKind, Ui};

use super::theme::{ease_out, focus_ring, mix, Look, RED};

/// Something that is pulled to a place, goes a little too far, and comes back.
#[derive(Clone, Copy, Default)]
struct Spring {
    at: f32,
    speed: f32,
}

impl Spring {
    fn step(&mut self, to: f32, stiffness: f32, damping: f32, time: f32) {
        // Small steps, or slow frames would throw it far away.
        let steps = (time / 0.004).ceil().clamp(1.0, 25.0);
        let part = time.min(0.1) / steps;
        for _ in 0..steps as usize {
            self.speed += ((to - self.at) * stiffness - self.speed * damping) * part;
            self.at += self.speed * part;
        }
    }

    fn is_still(&self, to: f32) -> bool {
        (self.at - to).abs() < 0.002 && self.speed.abs() < 0.02
    }
}

#[derive(Clone, Copy, Default)]
struct Motion {
    rise: Spring,
    sink: Spring,
}

/// A ring that goes out from a click.
#[derive(Clone, Copy)]
struct Ripple {
    at: Pos2,
    since: f64,
}

/// How thick a button is.
fn depth(height: f32) -> f32 {
    (height * 0.13).clamp(3.0, 9.0)
}

fn motion(ui: &Ui, id: Id, is_over: bool, is_down: bool) -> (f32, f32) {
    let context = ui.ctx();
    let time = context.input(|i| i.stable_dt).min(0.1);
    let (over, down) = (is_over as u8 as f32, is_down as u8 as f32);
    let mut motion = context.data(|d| d.get_temp::<Motion>(id)).unwrap_or_default();
    motion.rise.step(over, 380.0, 19.0, time);
    // It goes down at once, and comes up with a swing.
    let (stiffness, damping) = if is_down { (2400.0, 80.0) } else { (620.0, 20.0) };
    motion.sink.step(down, stiffness, damping, time);
    if motion.rise.is_still(over) && motion.sink.is_still(down) {
        motion = Motion { rise: Spring { at: over, speed: 0.0 }, sink: Spring { at: down, speed: 0.0 } };
    } else {
        context.request_repaint();
    }
    context.data_mut(|d| d.insert_temp(id, motion));
    (motion.rise.at, motion.sink.at)
}

/// Returns the place for what is on the button, which moves with it.
pub fn paint(ui: &Ui, response: &Response, look: Look) -> Rect {
    let rect = response.rect;
    let is_over = response.enabled() && (response.hovered() || response.has_focus());
    let is_down = response.enabled() && response.is_pointer_button_down_on();
    let (rise, sink) = motion(ui, response.id.with("motion"), is_over, is_down);
    let over = rise.clamp(0.0, 1.0);
    let painter = ui.painter();
    let radius = look.radius;

    let depth = depth(rect.height());
    // The block takes the whole place, with its top a little above the page.
    let up = (rise * depth * 0.55 - sink * depth * 1.3).max(-depth);
    let top = Rect::from_min_max(rect.min, rect.max - vec2(0.0, depth)).translate(vec2(0.0, -up)).expand2(vec2(rise * 2.0, 0.0));
    let height = depth + up;

    if over > 0.0 {
        let color = mix(look.over, RED, 0.55).gamma_multiply(0.42 * over * (1.0 - sink.clamp(0.0, 1.0) * 0.5));
        painter.add(Shadow { offset: [0, 6], blur: 30, spread: 1, color }.as_shape(rect, radius));
    }
    let dark = Color32::from_black_alpha(110);
    let shadow = Shadow { offset: [0, (3.0 + height * 0.6) as i8], blur: (6.0 + height * 1.4) as u8, spread: 0, color: dark };
    painter.add(shadow.as_shape(rect, radius));

    let face = mix(mix(look.fill, look.over, over), look.fill, sink.clamp(0.0, 1.0) * 0.6);
    let body = Rect::from_min_max(pos2(top.left(), top.top() + radius as f32), pos2(top.right(), rect.bottom()));
    let opaque = Color32::from_rgb(face.r(), face.g(), face.b());
    painter.rect_filled(body, radius, mix(opaque, Color32::BLACK, 0.52));
    painter.rect_filled(top, radius, face);
    // Light comes from above.
    painter.add(shine(top, radius as f32, 0.13 + 0.10 * over));
    painter.rect_stroke(top, radius, Stroke::new(1.0, Color32::from_white_alpha(18 + (52.0 * over) as u8)), StrokeKind::Inside);

    let inside = painter.with_clip_rect(top.shrink(1.5));
    sweep(ui, &inside, response.id, top, is_over);
    ripple(ui, &inside, response, top);
    if response.has_focus() {
        focus_ring(painter, Rect::from_min_max(top.min, body.max), radius);
    }
    top
}

/// White that fades towards the bottom, and follows the round corners.
fn shine(rect: Rect, radius: f32, strength: f32) -> Mesh {
    const ROWS: u32 = 12;
    let mut mesh = Mesh::default();
    let radius = radius.min(rect.height() / 2.0);
    for i in 0..=ROWS {
        // Closer together at the top, where the corners are.
        let part = (i as f32 / ROWS as f32).powi(2);
        let y = part * rect.height() * 0.8;
        let above = (radius - y).max(0.0);
        let inset = radius - (radius * radius - above * above).max(0.0).sqrt();
        let color = Color32::WHITE.gamma_multiply(strength * (1.0 - part));
        mesh.colored_vertex(pos2(rect.left() + inset, rect.top() + y), color);
        mesh.colored_vertex(pos2(rect.right() - inset, rect.top() + y), color);
        if i != 0 {
            let at = i * 2;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at, at + 1);
        }
    }
    mesh
}

/// A light goes over it once when the pointer comes.
fn sweep(ui: &Ui, inside: &Painter, id: Id, top: Rect, is_over: bool) {
    let at = ui.ctx().animate_bool_with_time(id.with("sweep"), is_over, 0.6);
    if !is_over || at >= 1.0 {
        return;
    }
    let slant = top.height() * 0.4;
    let x = lerp(top.left() - 40.0..=top.right() + 40.0, ease_out(at));
    let color = Color32::WHITE.gamma_multiply(0.24 * (at * std::f32::consts::PI).sin());
    for (width, part) in [(34.0, 0.4), (14.0, 1.0)] {
        let ends = [pos2(x + slant, top.top()), pos2(x - slant, top.bottom())];
        inside.line_segment(ends, Stroke::new(width, color.gamma_multiply(part)));
    }
}

fn ripple(ui: &Ui, inside: &Painter, response: &Response, top: Rect) {
    const TIME: f32 = 0.6;
    let context = ui.ctx();
    let id = response.id.with("ripple");
    let now = context.input(|i| i.time);
    if response.clicked() {
        let at = response.interact_pointer_pos().unwrap_or(top.center());
        context.data_mut(|d| d.insert_temp(id, Ripple { at, since: now }));
    }
    let Some(ripple) = context.data(|d| d.get_temp::<Ripple>(id)) else { return };
    let t = (now - ripple.since) as f32 / TIME;
    if t >= 1.0 {
        return context.data_mut(|d| d.remove::<Ripple>(id));
    }
    let size = ease_out(t) * top.width().max(top.height());
    inside.circle_filled(ripple.at, size, Color32::WHITE.gamma_multiply(0.24 * (1.0 - t)));
    inside.circle_stroke(ripple.at, size * 0.8, Stroke::new(3.0, Color32::WHITE.gamma_multiply(0.4 * (1.0 - t))));
    context.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_arrive_however_long_frames_take() {
        for time in [0.001, 0.016, 0.1, 3.0] {
            let (mut spring, mut furthest) = (Spring::default(), 0.0f32);
            for _ in 0..(2.0 / time) as usize + 20 {
                spring.step(1.0, 620.0, 20.0, time);
                furthest = furthest.max(spring.at);
            }
            assert!((spring.at - 1.0).abs() < 0.01 && furthest < 1.5, "{time}: {} {furthest}", spring.at);
        }
    }
}
