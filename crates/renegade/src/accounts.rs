// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegade/src/accounts.rs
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

//! Who plays: names and pictures that games show. Everyone has their own saves.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, Rgb, RgbImage, Rgba};
use renegadekernel::{User, FIRST_USER, MOST_USERS};
use serde::{Deserialize, Serialize};

use crate::data;
use crate::ui::logo;

/// Width and height of a picture, which games rely on.
pub const SIZE: u32 = 256;
/// As long as the console allows.
pub const LONGEST_NAME: usize = 10;
const NAME: &str = "Renegade";

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Account {
    /// 16 bytes as digits. The files of the account have it in their names.
    id: String,
    pub name: String,
}

/// Never empty. The first account is the one that was always there, and can change but not go.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    all: Vec<Account>,
    playing: usize,
}

fn digits(id: [u8; 16]) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

impl Default for Accounts {
    fn default() -> Accounts {
        Accounts { all: vec![Account { id: digits(FIRST_USER), name: NAME.into() }], playing: 0 }
    }
}

impl Account {
    /// The bytes behind the digits, if nobody broke the settings.
    fn bytes(&self) -> Option<[u8; 16]> {
        let number = u128::from_str_radix(&self.id, 16).ok()?;
        (self.id.len() == 32 && number != 0).then(|| number.to_be_bytes())
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The name, or another one while it is empty.
    pub fn shown_name(&self) -> &str {
        if self.name.trim().is_empty() { NAME } else { self.name.trim() }
    }

    /// `None` if the settings were broken, as this becomes part of a path.
    fn file(&self) -> Option<PathBuf> {
        self.bytes().map(|id| data::folder().join("accounts").join(format!("{}.jpg", digits(id))))
    }

    /// The picture as a JPEG. Without one of its own, an account has the logo.
    pub fn jpeg(&self) -> Vec<u8> {
        self.file().and_then(|file| std::fs::read(file).ok()).unwrap_or_else(|| encode(&logo_picture()).unwrap_or_default())
    }

    /// The same as red, green and blue.
    pub fn pixels(&self) -> RgbImage {
        let own = self.file().and_then(|file| open(&file).ok()).filter(|p| p.dimensions() == (SIZE, SIZE));
        own.unwrap_or_else(logo_picture)
    }

    /// Takes the middle of any picture. The file itself is not needed afterwards.
    pub fn set_picture(&self, from: &Path) -> Result<(), String> {
        self.put_picture(&square(open(from)?))
    }

    /// A picture that has the right size already.
    pub fn put_picture(&self, picture: &RgbImage) -> Result<(), String> {
        let file = self.file().ok_or("the settings of this account are broken")?;
        let write = || {
            std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
            std::fs::write(&file, encode(picture).map_err(std::io::Error::other)?)
        };
        write().map_err(|e| e.to_string())
    }

    /// Back to the logo.
    pub fn remove_picture(&self) {
        if let Some(file) = self.file() {
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Accounts {
    pub fn all(&self) -> &[Account] {
        &self.all
    }

    /// Settings can come from anywhere, so the number may be of nobody.
    pub fn index(&self) -> usize {
        self.playing.min(self.all.len().saturating_sub(1))
    }

    pub fn playing(&mut self) -> &mut Account {
        if self.all.is_empty() {
            *self = Accounts::default();
        }
        let i = self.index();
        &mut self.all[i]
    }

    pub fn find(&self, id: &str) -> Option<&Account> {
        self.all.iter().find(|a| a.id == id)
    }

    pub fn choose(&mut self, i: usize) {
        self.playing = i.min(self.all.len().saturating_sub(1));
    }

    pub fn is_full(&self) -> bool {
        self.all.len() >= MOST_USERS
    }

    /// Makes another account and plays as it.
    pub fn add(&mut self) {
        if self.is_full() {
            return;
        }
        // Each of these starts with other random numbers.
        let half = || RandomState::new().build_hasher().finish();
        let id = ((half() as u128) << 64 | half() as u128 | 1).to_be_bytes();
        self.all.push(Account { id: digits(id), name: format!("Player {}", self.all.len() + 1) });
        self.playing = self.all.len() - 1;
    }

    /// Whether the account that plays was made by the user.
    pub fn can_remove(&self) -> bool {
        self.index() != 0
    }

    /// Takes the account that plays off the list. Its saves stay where they are.
    pub fn remove(&mut self) {
        if self.can_remove() {
            self.all.remove(self.index());
            self.playing = 0;
        }
    }

    /// For the console, with the one that plays first.
    pub fn users(&self) -> Vec<User> {
        let mut users: Vec<_> = self.all.iter().collect();
        if !users.is_empty() {
            users.swap(0, self.index());
        }
        let user = |a: &Account| Some(User { id: a.bytes()?, name: a.shown_name().into(), picture: Arc::from(a.jpeg()) });
        users.into_iter().filter_map(user).collect()
    }
}

fn open(path: &Path) -> Result<RgbImage, String> {
    let mut reader = ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    // Small files can claim to be huge pictures.
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    let picture = reader.decode().map_err(|e| e.to_string())?;
    Ok(on_dark(&picture))
}

/// Without transparency, which these pictures cannot have.
fn on_dark(picture: &DynamicImage) -> RgbImage {
    const BEHIND: [f32; 3] = [20.0, 16.0, 18.0];
    let rgba = picture.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let Rgba([r, g, b, a]) = *rgba.get_pixel(x, y);
        let a = a as f32 / 255.0;
        let mix = |c: u8, behind: f32| (c as f32 * a + behind * (1.0 - a)).round() as u8;
        Rgb([mix(r, BEHIND[0]), mix(g, BEHIND[1]), mix(b, BEHIND[2])])
    })
}

fn square(picture: RgbImage) -> RgbImage {
    let (width, height) = picture.dimensions();
    let side = width.min(height);
    let middle = image::imageops::crop_imm(&picture, (width - side) / 2, (height - side) / 2, side, side).to_image();
    image::imageops::resize(&middle, SIZE, SIZE, FilterType::Lanczos3)
}

fn encode(picture: &RgbImage) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The logo with some room around it.
fn logo_picture() -> RgbImage {
    const LOGO: u32 = 176;
    let (side, rgba) = logo::icon();
    let logo = image::RgbaImage::from_raw(side, side, rgba).unwrap_or_default();
    let logo = image::imageops::resize(&logo, LOGO, LOGO, FilterType::Lanczos3);
    let mut all = image::RgbaImage::new(SIZE, SIZE);
    let edge = ((SIZE - LOGO) / 2) as i64;
    image::imageops::overlay(&mut all, &logo, edge, edge);
    on_dark(&DynamicImage::ImageRgba8(all))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_come_and_go() {
        let mut accounts = Accounts::default();
        assert_eq!((accounts.can_remove(), accounts.playing().shown_name()), (false, "Renegade"));
        accounts.add();
        accounts.add();
        accounts.playing().name = "Third".into();
        let users = accounts.users();
        assert_eq!((users.len(), users[0].name.as_str(), users[2].id), (3, "Third", FIRST_USER));
        assert!(users[0].id != users[1].id);
        accounts.remove();
        assert_eq!((accounts.all().len(), accounts.index()), (2, 0));
        accounts.remove();
        assert_eq!(accounts.all().len(), 2);
        (0..20).for_each(|_| accounts.add());
        assert_eq!(accounts.all().len(), MOST_USERS);
    }

    #[test]
    fn broken_settings_do_no_harm() {
        let mut accounts: Accounts = serde_json::from_str(r#"{"all": [], "playing": 7}"#).unwrap();
        assert!(accounts.users().is_empty());
        assert_eq!(accounts.playing().name, "Renegade");
        let bad: Accounts = serde_json::from_str(r#"{"all": [{"id": "../../x", "name": "x"}], "playing": 3}"#).unwrap();
        assert!(bad.users().is_empty() && bad.all()[0].file().is_none());
    }

    #[test]
    fn pictures_are_what_games_expect() {
        let jpeg = encode(&logo_picture()).unwrap();
        let back = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg).unwrap();
        assert_eq!((back.width(), back.height()), (SIZE, SIZE));
        // Smaller than what programs keep ready for it.
        assert!(jpeg.len() < 0x20000);
        let wide = RgbImage::from_fn(300, 100, |x, _| if (100..200).contains(&x) { Rgb([200, 0, 0]) } else { Rgb([0; 3]) });
        let square = square(wide);
        assert!(square.dimensions() == (SIZE, SIZE) && square.pixels().all(|p| p[0] > 150));
    }
}
