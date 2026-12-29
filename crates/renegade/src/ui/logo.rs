// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/ui/logo.rs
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

//! Renegade's own mark: an R made of a blade and a bolt, which come apart along a slash.

use super::mark::{draw, BLADE, BOLT};
use egui::{vec2, Color32, ColorImage, Context, Pos2, Rect, TextureHandle, TextureOptions, Ui};

/// Side and pixels of the picture for the window.
pub fn icon() -> (u32, Vec<u8>) {
    const SIDE: usize = 64;
    (SIDE as u32, draw(SIDE, &[BLADE, BOLT]))
}

pub struct Logo {
    halves: [TextureHandle; 2],
}

impl Logo {
    pub fn new(context: &Context) -> Logo {
        const SIDE: usize = 320;
        let load = |name: &str, shape| {
            let image = ColorImage::from_rgba_unmultiplied([SIDE; 2], &draw(SIDE, &[shape]));
            context.load_texture(name, image, TextureOptions::LINEAR.with_mipmap_mode(None))
        };
        Logo { halves: [load("blade", BLADE), load("bolt", BOLT)] }
    }

    pub fn paint(&self, ui: &Ui, rect: Rect, tint: Color32) {
        self.paint_apart(ui, rect, [(Pos2::ZERO, 0.0); 2], tint);
    }

    /// With each half moved away from its place by some pixels, and turned.
    pub fn paint_apart(&self, ui: &Ui, rect: Rect, moved: [(Pos2, f32); 2], tint: Color32) {
        for (half, (by, angle)) in self.halves.iter().zip(moved) {
            let image = egui::Image::new((half.id(), rect.size())).tint(tint);
            let image = if angle == 0.0 { image } else { image.rotate(angle, vec2(0.5, 0.5)) };
            image.paint_at(ui, rect.translate(by.to_vec2()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::mark::*;

    #[test]
    fn halves_do_not_touch() {
        for y in 0..64 {
            for x in 0..64 {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                assert!(!(is_inside(BLADE, x, y) && is_inside(BOLT, x, y)));
            }
        }
        assert!(is_inside(BLADE, 12.0, 20.0) && is_inside(BOLT, 35.0, 10.0) && !is_inside(BOLT, 35.0, 21.0));
    }
}
