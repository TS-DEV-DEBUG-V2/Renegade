// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/looks/mesh.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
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


//! Triangles, and how they are written for games.

pub type Point = [f32; 3];

pub fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn scaled(a: Point, by: f32) -> Point {
    a.map(|v| v * by)
}

pub fn unit(a: Point) -> Point {
    let long = a.iter().map(|v| v * v).sum::<f32>().sqrt();
    if long < 1e-9 { [0.0, 0.0, 1.0] } else { scaled(a, 1.0 / long) }
}

fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[derive(Clone, Copy, Debug)]
pub struct Corner {
    pub at: Point,
    pub normal: Point,
    /// The place in the picture.
    pub uv: [f32; 2],
}

#[derive(Clone, Default, Debug)]
pub struct Mesh {
    pub corners: Vec<Corner>,
    pub triangles: Vec<[u16; 3]>,
}

impl Mesh {
    /// A surface over two numbers from 0 to 1: `u` goes around to the right as seen from the front, `v` down.
    /// Light follows the surface, and not the triangles.
    pub fn surface(columns: usize, rows: usize, at: impl Fn(f32, f32) -> (Point, [f32; 2])) -> Mesh {
        const STEP: f32 = 0.004;
        let mut mesh = Mesh::default();
        for row in 0..=rows {
            for column in 0..=columns {
                let (u, v) = (column as f32 / columns as f32, row as f32 / rows as f32);
                let (point, uv) = at(u, v);
                // All points of a pole are the same, and only a bit next to it there is a slope.
                let inner = v.clamp(STEP * 2.0, 1.0 - STEP * 2.0);
                let change = |du: f32, dv: f32| add(at(u + du, inner + dv).0, scaled(at(u - du, inner - dv).0, -1.0));
                let normal = unit(cross(change(0.0, STEP), change(STEP, 0.0)));
                mesh.corners.push(Corner { at: point, normal, uv });
            }
        }
        let wide = columns as u16 + 1;
        for row in 0..rows as u16 {
            for column in 0..columns as u16 {
                let a = row * wide + column;
                let (b, c, d) = (a + 1, a + wide, a + wide + 1);
                mesh.triangles.extend([[a, c, b], [b, c, d]]);
            }
        }
        mesh.without_empty()
    }

    /// Triangles at poles have no area.
    fn without_empty(mut self) -> Mesh {
        let corners = &self.corners;
        self.triangles.retain(|t| {
            let [a, b, c] = t.map(|i| corners[i as usize].at);
            let area = cross(add(b, scaled(a, -1.0)), add(c, scaled(a, -1.0)));
            area.iter().map(|v| v * v).sum::<f32>() > 1e-8
        });
        self
    }

    pub fn ellipsoid(middle: Point, radii: Point, columns: usize, rows: usize) -> Mesh {
        Mesh::surface(columns, rows, |u, v| {
            let (around, down) = ((u - 0.5) * std::f32::consts::TAU, v * std::f32::consts::PI);
            let round = [down.sin() * around.sin(), down.cos(), down.sin() * around.cos()];
            (std::array::from_fn(|i| middle[i] + radii[i] * round[i]), [u, v])
        })
    }

    /// Something round along a line, with a thickness for each part of it.
    pub fn tube(columns: usize, rows: usize, line: impl Fn(f32) -> (Point, f32)) -> Mesh {
        Mesh::surface(columns, rows, |u, v| {
            let (middle, thick) = line(v);
            let along = unit(add(line(v + 0.01).0, scaled(line(v - 0.01).0, -1.0)));
            let side = unit(cross(along, if along[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] }));
            let other = cross(along, side);
            let (sin, cos) = (u * std::f32::consts::TAU).sin_cos();
            (std::array::from_fn(|i| middle[i] + (side[i] * cos - other[i] * sin) * thick), [u, v])
        })
    }

    pub fn join(&mut self, other: Mesh) {
        let first = self.corners.len() as u16;
        self.corners.extend(other.corners);
        self.triangles.extend(other.triangles.iter().map(|t| t.map(|i| i + first)));
    }

    /// The smallest and the largest of each direction.
    pub fn bounds(&self) -> [Point; 2] {
        let edge = |pick: fn(f32, f32) -> f32, from: f32| std::array::from_fn(|i| self.corners.iter().fold(from, |m, c| pick(m, c.at[i])));
        [edge(f32::min, f32::MAX), edge(f32::max, f32::MIN)]
    }

    /// Everything one after another, and where each kind of value is: places, normals, places in pictures, directions
    /// for the shine of hair, and how it shines. Then the same for the triangles.
    pub fn bytes(&self, has_uv: bool, is_hair: bool) -> (Vec<u8>, [(u32, u32); 6]) {
        let small = |v: f32| (v.clamp(-1.0, 1.0) * 511.0).round() as i32 as u32 & 0x3ff;
        let byte = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
        let all = |value: &dyn Fn(&Corner) -> Vec<u8>| self.corners.iter().flat_map(value).collect::<Vec<u8>>();
        let kinds = [
            all(&|c| [c.at[0], c.at[1], c.at[2], 1.0].iter().flat_map(|&v| half(v).to_le_bytes()).collect()),
            all(&|c| (small(c.normal[0]) | small(c.normal[1]) << 10 | small(c.normal[2]) << 20).to_le_bytes().into()),
            if has_uv { all(&|c| c.uv.iter().flat_map(|&v| half(v).to_le_bytes()).collect()) } else { Vec::new() },
            if is_hair {
                all(&|c| {
                    // Down along the hair.
                    let [x, y, z] = c.normal;
                    let down = unit([x * y, y * y - 1.0, z * y]);
                    vec![byte(down[0]), byte(down[1]), byte(down[2]), 127]
                })
            } else {
                Vec::new()
            },
            if is_hair { all(&|_| vec![255, 255, 0, 255]) } else { Vec::new() },
            self.triangles.iter().flatten().flat_map(|i| i.to_le_bytes()).collect(),
        ];
        let mut out = Vec::new();
        let places = kinds.map(|kind| {
            out.resize(out.len().next_multiple_of(16), 0);
            let at = out.len() as u32;
            out.extend_from_slice(&kind);
            (at, kind.len() as u32)
        });
        (out, places)
    }
}

/// A number with 16 bits. None here are so small or large that they need more than this.
fn half(v: f32) -> u16 {
    let bits = v.to_bits();
    let (sign, power) = ((bits >> 16 & 0x8000) as u16, (bits >> 23 & 0xff) as i32 - 112);
    if power <= 0 {
        return sign;
    }
    sign | ((power as u32) << 10 | bits >> 13 & 0x3ff).saturating_add(bits >> 12 & 1).min(0x7bff) as u16
}

#[test]
fn numbers_become_small() {
    assert_eq!([0.0, 1.0, -2.0, 0.5, 65504.0].map(half), [0, 0x3c00, 0xc000, 0x3800, 0x7bff]);
    // The next larger one is nearer.
    assert_eq!(half(1.0 + 1.9 / 1024.0), 0x3c02);
}

#[test]
fn light_comes_from_outside() {
    let ball = Mesh::ellipsoid([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 12, 8);
    for c in &ball.corners {
        let out: f32 = (0..3).map(|i| c.normal[i] * (c.at[i] - [1.0, 2.0, 3.0][i])).sum();
        assert!(out > 0.0, "{c:?}");
    }
    // Triangles are seen from outside, too.
    for t in &ball.triangles {
        let [a, b, c] = t.map(|i| ball.corners[i as usize].at);
        let side = cross(add(b, scaled(a, -1.0)), add(c, scaled(a, -1.0)));
        assert!((0..3).map(|i| side[i] * (a[i] + b[i] + c[i] - [3.0, 6.0, 9.0][i])).sum::<f32>() > 0.0);
    }
}
