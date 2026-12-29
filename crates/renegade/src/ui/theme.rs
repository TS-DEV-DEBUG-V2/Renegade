// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/theme.rs
//   Part of: renegade - the program itself: launcher, window, controllers, sound and menus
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

//! Colors, letters and the small things that all pages use.

use std::sync::Arc;

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Rect, Response,
    Sense, Stroke, StrokeKind, Ui,
};

pub const PANEL: Color32 = Color32::from_rgb(20, 18, 24);
pub const RAISED: Color32 = Color32::from_rgb(33, 30, 39);
pub const LINE: Color32 = Color32::from_rgb(52, 47, 60);
pub const TEXT: Color32 = Color32::from_rgb(244, 240, 243);
pub const DIM: Color32 = Color32::from_rgb(163, 154, 168);
pub const RED: Color32 = Color32::from_rgb(255, 46, 69);
pub const DARK_RED: Color32 = Color32::from_rgb(122, 20, 36);

/// The family for names and titles.
pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}

pub fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

/// From 0 to 1, fast at first.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

pub fn ease_in(t: f32) -> f32 {
    t.clamp(0.0, 1.0).powi(3)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}

/// The host's own letters where they are known to be, and egui's everywhere else.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut usual = fonts.families[&FontFamily::Proportional].clone();
    let host = std::env::var_os("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts"));
    let mut add = |name: &str, file: &str, down: f32| {
        let bytes = std::fs::read(host.as_ref()?.join(file)).ok()?;
        // Bahnschrift sits higher in its lines than others.
        let tweak = egui::FontTweak { y_offset_factor: down, ..Default::default() };
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes).tweak(tweak)));
        Some(name.to_string())
    };
    let (body, head) = (add("body", "segoeui.ttf", 0.0), add("head", "bahnschrift.ttf", 0.13));
    let mut titles = usual.clone();
    if let Some(body) = body {
        usual.insert(0, body);
    }
    if let Some(head) = head {
        titles.insert(0, head);
    }
    fonts.families.insert(FontFamily::Proportional, usual);
    fonts.families.insert(FontFamily::Name("title".into()), titles);
    fonts
}

pub fn context() -> egui::Context {
    let context = egui::Context::default();
    context.set_fonts(fonts());
    context.set_theme(egui::Theme::Dark);
    context.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(10.0, 10.0);
        style.spacing.slider_width = 220.0;
        style.spacing.interact_size.y = 30.0;
        style.spacing.button_padding = vec2(14.0, 6.0);
        style.spacing.combo_width = 220.0;
        style.spacing.scroll = egui::style::ScrollStyle {
            foreground_color: true,
            dormant_handle_opacity: 0.35,
            active_handle_opacity: 0.5,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            ..egui::style::ScrollStyle::thin()
        };
        for (kind, font) in style.text_styles.iter_mut() {
            font.size = if *kind == egui::TextStyle::Small { 12.5 } else { 15.0 };
        }
        // Clicks are answered at once, and only what moves far takes time.
        style.animation_time = 0.14;
        style.interaction.selectable_labels = false;
        let v = &mut style.visuals;
        v.override_text_color = Some(TEXT);
        v.panel_fill = Color32::TRANSPARENT;
        v.window_fill = PANEL;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.extreme_bg_color = Color32::from_rgb(9, 8, 11);
        v.selection.bg_fill = RED.gamma_multiply(0.75);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.slider_trailing_fill = true;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        for (widget, fill) in [
            (&mut v.widgets.inactive, RAISED),
            (&mut v.widgets.hovered, Color32::from_rgb(48, 43, 56)),
            (&mut v.widgets.active, DARK_RED),
            (&mut v.widgets.open, Color32::from_rgb(48, 43, 56)),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::NONE;
            widget.corner_radius = CornerRadius::same(8);
            widget.expansion = 0.0;
        }
    });
    context
}

/// A red line around whatever the keyboard or a gamepad is at.
pub fn focus_ring(painter: &Painter, rect: Rect, radius: u8) {
    painter.rect_stroke(rect.expand(3.0), radius + 3, Stroke::new(2.0, RED), StrokeKind::Outside);
}

/// How a button looks at rest and under the pointer.
#[derive(Clone, Copy)]
pub struct Look {
    pub fill: Color32,
    pub over: Color32,
    pub text: Color32,
    pub radius: u8,
}

pub const PLAIN: Look = Look { fill: RAISED, over: Color32::from_rgb(58, 51, 68), text: TEXT, radius: 9 };
pub const STRONG: Look = Look { fill: RED, over: Color32::from_rgb(255, 88, 82), text: Color32::WHITE, radius: 12 };
pub const CHOSEN: Look = Look { fill: DARK_RED, over: Color32::from_rgb(160, 30, 50), text: TEXT, radius: 9 };

/// Paints a button that answers: it grows and glows under the pointer, gives way when pressed, and a ring goes out from
/// where it was clicked. Returns the place for what is on it, which itself never moves.
pub fn paint_button(ui: &Ui, response: &Response, look: Look) -> Rect {
    const RIPPLE: f32 = 0.45;
    let context = ui.ctx();
    let rect = response.rect;
    let is_over = response.enabled() && (response.hovered() || response.has_focus());
    let over = ease_out(context.animate_bool_with_time(response.id.with("over"), is_over, 0.22));
    let down = context.animate_bool_with_time(response.id.with("down"), response.is_pointer_button_down_on(), 0.09);
    let shape = rect.expand(over * 2.0 - down * 4.0);
    let painter = ui.painter();
    if over > 0.0 {
        let color = mix(look.over, RED, 0.5).gamma_multiply(0.30 * over * (1.0 - down * 0.6));
        painter.add(egui::Shadow { offset: [0, 5], blur: 22, spread: 0, color }.as_shape(shape, look.radius));
    }
    painter.rect_filled(shape, look.radius, mix(mix(look.fill, look.over, over), look.fill, down * 0.5));
    let edge = Color32::WHITE.gamma_multiply(0.20 * over);
    painter.rect_stroke(shape, look.radius, Stroke::new(1.0, edge), StrokeKind::Inside);

    // A light goes over it once when the pointer comes.
    let sweep = context.animate_bool_with_time(response.id.with("sweep"), is_over, 0.55);
    let inside = painter.with_clip_rect(shape.shrink(1.5));
    if is_over && sweep < 1.0 {
        let x = egui::lerp(shape.left() - 30.0..=shape.right() + 30.0, ease_out(sweep));
        let color = Color32::WHITE.gamma_multiply(0.22 * (sweep * std::f32::consts::PI).sin());
        let slant = shape.height() * 0.35;
        for (width, part) in [(26.0, 0.45), (12.0, 1.0)] {
            let ends = [pos2(x + slant, shape.top()), pos2(x - slant, shape.bottom())];
            inside.line_segment(ends, Stroke::new(width, color.gamma_multiply(part)));
        }
    }
    let id = response.id.with("ripple");
    if response.clicked() {
        let at = response.interact_pointer_pos().unwrap_or(rect.center());
        // Not inside of the other call, which would wait for itself.
        let now = context.input(|i| i.time);
        context.data_mut(|d| d.insert_temp(id, (at, now)));
    }
    if let Some((at, since)) = context.data(|d| d.get_temp::<(egui::Pos2, f64)>(id)) {
        let t = (context.input(|i| i.time) - since) as f32 / RIPPLE;
        if t < 1.0 {
            let color = Color32::WHITE.gamma_multiply(0.26 * (1.0 - t));
            inside.circle_filled(at, ease_out(t) * rect.width().max(rect.height()), color);
            context.request_repaint();
        } else {
            context.data_mut(|d| d.remove::<(egui::Pos2, f64)>(id));
        }
    }
    if response.has_focus() {
        focus_ring(painter, shape, look.radius);
    }
    rect
}

/// A button with a word on it.
pub fn button(ui: &mut Ui, label: &str, look: Look) -> Response {
    let galley = ui.painter().layout_no_wrap(label.into(), text(15.0), look.text);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(30.0, 14.0), Sense::click());
    paint_button(ui, &response, look);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.text);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response
}

/// The one button that matters most.
pub fn main_button(ui: &mut Ui, rect: Rect, label: &str, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, ui.id().with(("main", label)), sense);
    if enabled {
        paint_button(ui, &response, STRONG);
    } else {
        ui.painter().rect_filled(rect, STRONG.radius, RAISED);
    }
    let color = if enabled { Color32::WHITE } else { DIM };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, title(20.0), color);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    response
}

/// A switch that is on or off.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::click());
    if response.clicked() {
        *on ^= true;
        response.mark_changed();
    }
    let at = ui.ctx().animate_bool(response.id, *on);
    let painter = ui.painter();
    let over = ui.ctx().animate_bool_with_time(response.id.with("over"), response.hovered(), 0.18);
    let glow = egui::Shadow { offset: [0, 0], blur: 14, spread: 0, color: mix(TEXT, RED, at).gamma_multiply(0.28 * over) };
    painter.add(glow.as_shape(rect, 13));
    painter.rect_filled(rect, 13, mix(RAISED, RED, at));
    let slide = at * at * (3.0 - 2.0 * at);
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, slide);
    painter.circle_filled(pos2(x, rect.center().y), 9.0 + over, mix(DIM, Color32::WHITE, at.max(over * 0.7)));
    if response.has_focus() {
        focus_ring(painter, rect, 13);
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, label));
    response
}

/// A setting: what it is on the left, and what changes it on the right.
pub fn setting<R>(ui: &mut Ui, name: &str, note: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let result = ui.horizontal(|ui| {
        ui.set_min_height(46.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.set_width((ui.available_width() - 260.0).max(160.0));
            ui.add_space(if note.is_empty() { 12.0 } else { 3.0 });
            ui.label(egui::RichText::new(name).size(16.0));
            if !note.is_empty() {
                ui.label(egui::RichText::new(note).size(13.0).color(DIM));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add).inner
    });
    ui.separator();
    result.inner
}

pub fn heading(ui: &mut Ui, name: &str) {
    ui.add_space(20.0);
    ui.label(egui::RichText::new(name).font(title(23.0)));
    ui.add_space(4.0);
}
