// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/symbols.rs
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

//! A font with the console's buttons, made here. Programs show them in their hints, by codes that only the console's own
//! font has.

type Point = (f32, f32);

const EM: u16 = 1000;
const ASCENT: i16 = 880;
const DESCENT: i16 = -120;
/// The middle of every symbol.
const MIDDLE: Point = (500.0, 370.0);

/// Outlines in a space 10 units high. The first of each is the outside, the others are holes in it.
fn letter(name: char) -> &'static [&'static [Point]] {
    match name {
        'A' => &[
            &[(0., 0.), (1.9, 0.), (2.6, 2.2), (5.4, 2.2), (6.1, 0.), (8., 0.), (5., 10.), (3., 10.)],
            &[(3.1, 3.9), (4.9, 3.9), (4., 7.2)],
        ],
        'B' => &[
            &[
                (0., 0.), (4., 0.), (5.6, 0.7), (6.4, 2.1), (6.3, 3.9), (5.2, 5.2), (6., 6.3), (6., 8.), (5.2, 9.4),
                (3.8, 10.), (0., 10.),
            ],
            &[(1.9, 1.7), (3.7, 1.7), (4.4, 2.3), (4.4, 3.6), (3.7, 4.3), (1.9, 4.3)],
            &[(1.9, 6.), (3.5, 6.), (4.1, 6.5), (4.1, 7.8), (3.5, 8.3), (1.9, 8.3)],
        ],
        'X' => &[&[
            (0., 0.), (2.2, 0.), (4., 3.3), (5.8, 0.), (8., 0.), (5.2, 5.1), (7.8, 10.), (5.6, 10.), (4., 7.), (2.4, 10.),
            (0.2, 10.), (2.8, 5.1),
        ]],
        'Y' => &[&[
            (3.05, 0.), (4.95, 0.), (4.95, 4.), (8., 10.), (5.9, 10.), (4., 6.), (2.1, 10.), (0., 10.), (3.05, 4.),
        ]],
        'L' => &[&[(0., 0.), (5.5, 0.), (5.5, 1.8), (1.9, 1.8), (1.9, 10.), (0., 10.)]],
        'R' => &[
            &[
                (0., 0.), (1.9, 0.), (1.9, 3.6), (3.1, 3.6), (4.7, 0.), (6.8, 0.), (4.9, 4.1), (6., 5.2), (6.3, 6.8),
                (5.9, 8.6), (4.8, 9.7), (3.6, 10.), (0., 10.),
            ],
            &[(1.9, 5.3), (3.5, 5.3), (4.4, 6.1), (4.4, 7.4), (3.5, 8.3), (1.9, 8.3)],
        ],
        'S' => &[&[
            (0., 0.6), (1.5, 0.1), (3., 0.), (5., 0.6), (6., 2.2), (5.8, 4.1), (4.5, 5.3), (2.3, 6.2), (1.9, 7.1),
            (2.3, 8.1), (3.3, 8.4), (5.3, 7.9), (5.3, 9.6), (3.3, 10.), (1.2, 9.5), (0., 7.8), (0., 6.), (1., 4.8),
            (3.6, 3.6), (4.1, 2.7), (3.6, 1.8), (2.6, 1.6), (0., 2.4),
        ]],
        'Z' => &[&[
            (0., 0.), (6.5, 0.), (6.5, 1.8), (2.4, 1.8), (6.5, 8.4), (6.5, 10.), (0.3, 10.), (0.3, 8.2), (4., 8.2),
            (0., 1.6),
        ]],
        '+' => &[&[
            (3., 1.), (5., 1.), (5., 4.), (8., 4.), (8., 6.), (5., 6.), (5., 9.), (3., 9.), (3., 6.), (0., 6.), (0., 4.),
            (3., 4.),
        ]],
        '-' => &[&[(0., 4.), (8., 4.), (8., 6.), (0., 6.)]],
        '^' => &[&[(0., 2.), (8., 2.), (4., 8.)]],
        'v' => &[&[(0., 8.), (8., 8.), (4., 2.)]],
        '<' => &[&[(7., 1.), (7., 9.), (1., 5.)]],
        '>' => &[&[(1., 1.), (1., 9.), (7., 5.)]],
        'h' => &[&[(1., 0.5), (3.2, 0.5), (3.2, 3.2), (4.8, 3.2), (4.8, 0.5), (7., 0.5), (7., 5.), (8., 5.), (4., 9.5), (0., 5.), (1., 5.)]],
        // Arrows to the corners, and a stick seen from above.
        '1' => &[&[(8., 9.), (0.5, 9.), (8., 1.5)]],
        '2' => &[&[(8., 1.), (8., 8.5), (0.5, 1.)]],
        '3' => &[&[(0., 1.), (7.5, 1.), (0., 8.5)]],
        '4' => &[&[(0., 9.), (0., 1.5), (7.5, 9.)]],
        'o' => &[
            &[(8., 5.), (7.5, 7.), (6., 8.5), (4., 9.), (2., 8.5), (0.5, 7.), (0., 5.), (0.5, 3.), (2., 1.5), (4., 1.), (6., 1.5), (7.5, 3.)],
            &[(7., 5.), (6.6, 6.5), (5.5, 7.6), (4., 8.), (2.5, 7.6), (1.4, 6.5), (1., 5.), (1.4, 3.5), (2.5, 2.4), (4., 2.), (5.5, 2.4), (6.6, 3.5)],
        ],
        // A gear, a page with lines, and a check mark.
        'g' => &[
            &[
                (7.88, 4.12), (9.14, 4.28), (9.14, 5.72), (7.88, 5.88), (7.54, 6.7), (8.32, 7.7), (7.3, 8.72),
                (6.3, 7.94), (5.48, 8.28), (5.32, 9.54), (3.88, 9.54), (3.72, 8.28), (2.9, 7.94), (1.9, 8.72),
                (0.88, 7.7), (1.66, 6.7), (1.32, 5.88), (0.06, 5.72), (0.06, 4.28), (1.32, 4.12), (1.66, 3.3),
                (0.88, 2.3), (1.9, 1.28), (2.9, 2.06), (3.72, 1.72), (3.88, 0.46), (5.32, 0.46), (5.48, 1.72),
                (6.3, 2.06), (7.3, 1.28), (8.32, 2.3), (7.54, 3.3),
            ],
            &[
                (6.2, 5.), (5.99, 5.8), (5.4, 6.39), (4.6, 6.6), (3.8, 6.39), (3.21, 5.8), (3., 5.), (3.21, 4.2),
                (3.8, 3.61), (4.6, 3.4), (5.4, 3.61), (5.99, 4.2),
            ],
        ],
        's' => &[
            &[(0.5, 0.5), (7.5, 0.5), (7.5, 9.5), (0.5, 9.5)],
            &[(2., 7.), (6., 7.), (6., 7.8), (2., 7.8)],
            &[(2., 4.6), (6., 4.6), (6., 5.4), (2., 5.4)],
            &[(2., 2.2), (4.6, 2.2), (4.6, 3.), (2., 3.)],
        ],
        'c' => &[&[(3., 1.5), (8.5, 7.8), (7.2, 9.), (3., 4.2), (1.2, 6.), (0., 4.8)]],
        _ => &[],
    }
}

/// What is around the letters.
#[derive(Clone, Copy, PartialEq)]
enum Frame {
    Round,
    Wide,
    None,
}

/// Each symbol, and the codes it has. The console's font has most of them in two styles.
const SYMBOLS: [(&str, Frame, &[u16]); 33] = [
    ("A", Frame::Round, &[0xe0a0, 0xe0e0]),
    ("B", Frame::Round, &[0xe0a1, 0xe0e1]),
    ("X", Frame::Round, &[0xe0a2, 0xe0e2]),
    ("Y", Frame::Round, &[0xe0a3, 0xe0e3]),
    ("L", Frame::Wide, &[0xe0a4, 0xe0e4]),
    ("R", Frame::Wide, &[0xe0a5, 0xe0e5]),
    ("ZL", Frame::Wide, &[0xe0a6, 0xe0e6]),
    ("ZR", Frame::Wide, &[0xe0a7, 0xe0e7]),
    ("SL", Frame::Wide, &[0xe0a8, 0xe0e8]),
    ("SR", Frame::Wide, &[0xe0a9, 0xe0e9]),
    ("+", Frame::None, &[0xe0aa, 0xe0af, 0xe0ea]),
    ("^", Frame::Round, &[0xe0ab, 0xe0eb]),
    ("v", Frame::Round, &[0xe0ac, 0xe0ec]),
    ("<", Frame::Round, &[0xe0ad, 0xe0ed]),
    (">", Frame::Round, &[0xe0ae, 0xe0ee]),
    ("+", Frame::Round, &[0xe0b3, 0xe0ef, 0xe0f1]),
    ("-", Frame::Round, &[0xe0b4, 0xe0f0, 0xe0f2]),
    ("h", Frame::Round, &[0xe0f4]),
    ("L", Frame::Round, &[0xe0c1, 0xe101, 0xe104]),
    ("R", Frame::Round, &[0xe0c2, 0xe102, 0xe105]),
    ("g", Frame::None, &[0xe130]),
    ("s", Frame::None, &[0xe139]),
    ("^", Frame::None, &[0xe092, 0xe147]),
    ("v", Frame::None, &[0xe093, 0xe148]),
    ("<", Frame::None, &[0xe091, 0xe149]),
    (">", Frame::None, &[0xe090, 0xe14a]),
    ("1", Frame::None, &[0xe094]),
    ("2", Frame::None, &[0xe095]),
    ("3", Frame::None, &[0xe096]),
    ("4", Frame::None, &[0xe097]),
    ("o", Frame::Round, &[0xe0c0, 0xe100, 0xe103]),
    ("c", Frame::None, &[0xe14b]),
    ("", Frame::None, &[0x20]),
];

type Outline = Vec<(i16, i16)>;

/// Rounds an outline to the grid, and makes it run clockwise if it is `filled`, or the other way for a hole.
fn oriented(points: &[Point], filled: bool) -> Outline {
    let next = points.iter().cycle().skip(1);
    let area: f32 = points.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    let mut out: Outline = points.iter().map(|p| (p.0.round() as i16, p.1.round() as i16)).collect();
    if (area < 0.0) != filled {
        out.reverse();
    }
    out
}

fn outlines(letters: &str, frame: Frame) -> Vec<Outline> {
    const RADIUS: f32 = 440.0;
    const WIDE: (f32, f32, f32) = (480.0, 320.0, 160.0);
    const SPACE: f32 = 1.5;
    // The middles of the corners, and how round they are.
    let (across, up, radius) = match frame {
        Frame::Round => (0.0, 0.0, RADIUS),
        Frame::Wide => (WIDE.0 - WIDE.2, WIDE.1 - WIDE.2, WIDE.2),
        Frame::None => (0.0, 0.0, 0.0),
    };
    let mut out = Vec::new();
    if frame != Frame::None {
        const STEPS: usize = 40;
        let points: Vec<Point> = (0..STEPS)
            .map(|i| {
                let (y, x) = ((i as f32 + 0.5) / STEPS as f32 * std::f32::consts::TAU).sin_cos();
                (MIDDLE.0 + x * radius + across * x.signum(), MIDDLE.1 + y * radius + up * y.signum())
            })
            .collect();
        out.push(oriented(&points, true));
    }
    let shapes: Vec<_> = letters.chars().map(letter).collect();
    let width = |shape: &[&[Point]]| shape.iter().flat_map(|c| c.iter()).fold(0f32, |w, p| w.max(p.0));
    let total: f32 = shapes.iter().map(|s| width(s) + SPACE).sum::<f32>() - SPACE;
    let scale = match frame {
        Frame::None => 88.0,
        _ if shapes.len() > 1 => 42.0,
        _ => 50.0,
    };
    let mut left = MIDDLE.0 - total * scale / 2.0;
    for shape in shapes {
        for (i, outline) in shape.iter().enumerate() {
            let place = |p: &Point| (left + p.0 * scale, MIDDLE.1 + (p.1 - 5.0) * scale);
            // Letters are cut out of the frame, and what is inside of them is filled again.
            out.push(oriented(&outline.iter().map(place).collect::<Vec<_>>(), (i == 0) == (frame == Frame::None)));
        }
        left += (width(shape) + SPACE) * scale;
    }
    out
}

fn words(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|&v| (v as u16).to_be_bytes()).collect()
}

fn glyph(outlines: &[Outline]) -> Vec<u8> {
    let points: Outline = outlines.concat();
    if points.is_empty() {
        return Vec::new();
    }
    let ends = outlines.iter().scan(-1, |end, o| {
        *end += o.len() as i32;
        Some(*end)
    });
    let of = |pick: fn(&(i16, i16)) -> i16| points.iter().map(pick);
    let bounds = [of(|p| p.0).min(), of(|p| p.1).min(), of(|p| p.0).max(), of(|p| p.1).max()];
    let mut header = vec![outlines.len() as i32];
    header.extend(bounds.iter().map(|b| b.unwrap_or(0) as i32));
    header.extend(ends);
    // No instructions.
    header.push(0);
    let mut out = words(&header);
    // Every point is on the outline, with steps of 16 bits.
    out.extend(vec![1u8; points.len()]);
    for pick in [|p: &(i16, i16)| p.0 as i32, |p: &(i16, i16)| p.1 as i32] {
        let mut last = 0;
        for v in points.iter().map(pick) {
            out.extend(words(&[v - last]));
            last = v;
        }
    }
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// Which glyph each code has, in the form with one segment for each code.
fn codes(map: &[(u16, usize)]) -> Vec<u8> {
    let last = (0xffff, 0);
    let segments: Vec<(u16, usize)> = map.iter().copied().chain([last]).collect();
    let count = segments.len() as i32;
    let step = 31 - (count as u32).leading_zeros() as i32;
    let range = 2 << step;
    let mut table = vec![4, 16 + count * 8, 0, count * 2, range, step, count * 2 - range];
    table.extend(segments.iter().map(|s| s.0 as i32));
    table.push(0);
    table.extend(segments.iter().map(|s| s.0 as i32));
    // Added to a code, this gives its glyph.
    table.extend(segments.iter().map(|s| s.1 as i32 - s.0 as i32));
    table.extend(segments.iter().map(|_| 0));
    // One table, for Unicode on Windows, which is the one that everybody reads. It starts after 12 bytes.
    [words(&[0, 1, 3, 1, 0, 12]), words(&table)].concat()
}

fn checksum(data: &[u8]) -> u32 {
    let word = |b: &[u8]| b.iter().enumerate().fold(0, |sum, (i, &v)| sum | (v as u32) << (24 - i * 8));
    data.chunks(4).fold(0u32, |sum, b| sum.wrapping_add(word(b)))
}

/// What the font is called. Some programs refuse fonts without names.
fn naming() -> Vec<u8> {
    const NAMES: [(i32, &str); 5] =
        [(1, "Renegade Symbols"), (2, "Regular"), (3, "Renegade Symbols"), (4, "Renegade Symbols"), (6, "RenegadeSymbols")];
    let mut table = words(&[0, NAMES.len() as i32, 6 + NAMES.len() as i32 * 12]);
    let mut text = Vec::new();
    for (number, name) in NAMES {
        // For Windows, in English.
        table.extend(words(&[3, 1, 0x409, number, name.len() as i32 * 2, text.len() as i32]));
        text.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
    }
    table.extend(text);
    table
}

/// Weight, sizes and which codes there are, for Windows and everybody who reads the same.
fn measures(first: u16, last: u16) -> Vec<u8> {
    let (em, ascent, descent) = (EM as i32, ASCENT as i32, DESCENT as i32);
    let mut out = words(&[1, em, 400, 5, 0]);
    // Small and raised letters, a line through them, and no family.
    out.extend(words(&[em / 2, em / 2, 0, 0, em / 2, em / 2, 0, em / 2, 50, 300, 0]));
    out.extend([0; 10]);
    // The range for codes of one's own, which is bit 60.
    out.extend([0u32, 1 << 28, 0, 0].iter().flat_map(|v| v.to_be_bytes()));
    out.extend(b"RNGD");
    out.extend(words(&[0x40, first as i32, last as i32, ascent, descent, 0, ascent, -descent]));
    out.extend([1u32, 0].iter().flat_map(|v| v.to_be_bytes()));
    out
}

/// The whole font as a TrueType file.
pub fn font() -> Vec<u8> {
    // The first glyph stands for everything that is not there.
    let mut glyphs = vec![Vec::new()];
    let mut map = Vec::new();
    for (letters, frame, list) in SYMBOLS {
        map.extend(list.iter().map(|&code| (code, glyphs.len())));
        glyphs.push(glyph(&outlines(letters, frame)));
    }
    map.sort();
    let count = glyphs.len() as i32;
    let starts = glyphs.iter().scan(0, |at, g| {
        *at += g.len() as u32;
        Some(*at)
    });
    let places: Vec<u8> = std::iter::once(0).chain(starts).flat_map(u32::to_be_bytes).collect();
    let version = [1, 0];
    let (em, ascent, descent) = (EM as i32, ASCENT as i32, DESCENT as i32);
    let mut head = words(&version);
    head.extend(words(&[1, 0, 0, 0, 0x5f0f, 0x3cf5, 3, em, 0, 0, 0, 0, 0, 0, 0, 0]));
    // Bounds, no style, the smallest size, direction, and places of 32 bits.
    head.extend(words(&[0, descent, em, ascent, 0, 8, 2, 1, 0]));
    let mut across = words(&version);
    across.extend(words(&[ascent, descent, 0, em, 0, 0, em, 1, 0, 0, 0, 0, 0, 0, 0, count]));
    let mut most = words(&version);
    most.extend(words(&[count, 200, 8, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]));
    let mut names = words(&[3, 0]);
    names.extend([0; 28]);
    let widths = (0..count).flat_map(|_| words(&[em, 0])).collect();
    let ends = (map[0].0, map[map.len() - 1].0);
    let tables: [(&[u8; 4], Vec<u8>); 10] = [
        (b"OS/2", measures(ends.0, ends.1)),
        (b"cmap", codes(&map)),
        (b"glyf", glyphs.concat()),
        (b"head", head),
        (b"hhea", across),
        (b"hmtx", widths),
        (b"loca", places),
        (b"maxp", most),
        (b"name", naming()),
        (b"post", names),
    ];
    let mut out = [words(&version), words(&[10, 128, 3, 32])].concat();
    let mut at = out.len() + tables.len() * 16;
    let mut body = Vec::new();
    for (name, data) in &tables {
        out.extend_from_slice(*name);
        [checksum(data), at as u32, data.len() as u32].iter().for_each(|v| out.extend(v.to_be_bytes()));
        body.extend_from_slice(data);
        body.resize(body.len().next_multiple_of(4), 0);
        at = 12 + tables.len() * 16 + body.len();
    }
    out.extend(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_lie_inside_their_frames() {
        for (letters, frame, _) in SYMBOLS {
            for outline in outlines(letters, frame) {
                for (x, y) in outline {
                    assert!((0..=EM as i16).contains(&x) && (DESCENT..=ASCENT).contains(&y), "{letters}: {x} {y}");
                }
            }
        }
    }

    #[test]
    fn has_every_code() {
        if let Ok(path) = std::env::var("SAVE_FONT") {
            std::fs::write(path, font()).unwrap();
        }
        let font = font();
        assert_eq!(font[..6], [0, 1, 0, 0, 0, 10]);
        // Every table lies inside the file and has the right sum.
        for entry in font[12..12 + 10 * 16].chunks_exact(16) {
            let word = |i: usize| u32::from_be_bytes(entry[i * 4..i * 4 + 4].try_into().unwrap());
            let data = &font[word(2) as usize..][..word(3) as usize];
            assert_eq!(checksum(data), word(1));
        }
    }
}
