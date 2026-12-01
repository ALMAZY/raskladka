// SPDX-License-Identifier: GPL-3.0-or-later
//! Tray icon: a rounded square with "EN" / "RU", drawn with a tiny pixel font
//! so both front-ends get the same picture without a font renderer.

use crate::layout::Lang;

/// 5x7 glyphs, one row per byte, bit 4 = leftmost pixel.
fn glyph(c: char) -> [u8; 7] {
    match c {
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        _ => [0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00],
    }
}

/// Icon state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconState {
    /// Working, automatic switching on in this program.
    Active,
    /// Paused (switching off, or the program is excluded).
    Paused,
    /// Cannot work (no access, no layouts).
    Error,
}

/// Renders a `size` x `size` RGBA image (straight alpha, row-major, top row first).
pub fn render(size: usize, lang: Option<Lang>, state: IconState) -> Vec<u8> {
    let bg: [u8; 3] = match state {
        IconState::Active => [0x25, 0x63, 0xEB],
        IconState::Paused => [0x6B, 0x72, 0x80],
        IconState::Error => [0xDC, 0x26, 0x26],
    };
    let text = match (state, lang) {
        (IconState::Error, _) => "!",
        (_, Some(Lang::En)) => "EN",
        (_, Some(Lang::Ru)) => "RU",
        (_, None) => "..",
    };
    let mut px = vec![0u8; size * size * 4];
    // Rounded square background.
    let r = (size as f32 * 0.2).max(1.0);
    let s = size as f32;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = fx.clamp(r, s - r);
            let cy = fy.clamp(r, s - r);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            let a = (r - d + 0.5).clamp(0.0, 1.0);
            let i = (y * size + x) * 4;
            px[i..i + 3].copy_from_slice(&bg);
            px[i + 3] = (a * 255.0) as u8;
        }
    }
    // Text: scale the 5x7 font so two glyphs plus a gap fill ~80% of the width.
    let n = text.chars().count();
    let cols = n * 5 + (n - 1);
    let scale = ((size as f32 * 0.84) / cols as f32).floor().max(1.0) as usize;
    let (tw, th) = (cols * scale, 7 * scale);
    let (ox, oy) = ((size.saturating_sub(tw)) / 2, (size.saturating_sub(th)) / 2);
    for (gi, c) in text.chars().enumerate() {
        let g = glyph(c);
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (0x10 >> col) == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let x = ox + (gi * 6 + col) * scale + dx;
                        let y = oy + row * scale + dy;
                        if x < size && y < size {
                            let i = (y * size + x) * 4;
                            px[i..i + 4].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
                        }
                    }
                }
            }
        }
    }
    px
}
