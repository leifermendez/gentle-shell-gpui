//! ANSI / 256 / truecolor → the active theme's terminal palette.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use gpui_kit::{Hsla, Rgba};

use crate::shared::themes::{self, TermColors};

const fn hex(v: u32) -> Rgb {
    Rgb {
        r: (v >> 16) as u8,
        g: (v >> 8) as u8,
        b: v as u8,
    }
}

/// The active theme's default background, opaque. Only used where an opaque
/// background is needed (inverse video, cursor text, OSC 11 replies); the
/// default cell background stays transparent so the pane shows through.
pub(crate) fn background_default() -> Rgb {
    themes::term(|t| hex(t.bg))
}

fn indexed_in(t: &TermColors, index: u8) -> Rgb {
    match index {
        0..=15 => hex(t.ansi[index as usize]),
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Rgb {
                r: level(i / 36),
                g: level((i / 6) % 6),
                b: level(i % 6),
            }
        }
        232..=255 => {
            let v = 8 + (index - 232) * 10;
            Rgb { r: v, g: v, b: v }
        }
    }
}

fn dim(rgb: Rgb) -> Rgb {
    let f = |v: u8| (v as u16 * 2 / 3) as u8;
    Rgb {
        r: f(rgb.r),
        g: f(rgb.g),
        b: f(rgb.b),
    }
}

fn named_in(t: &TermColors, color: NamedColor) -> Rgb {
    use NamedColor::*;
    match color {
        Foreground | BrightForeground => hex(t.fg),
        Background => hex(t.bg),
        Cursor => hex(t.cursor),
        DimForeground => hex(t.dim_fg),
        DimBlack | DimRed | DimGreen | DimYellow | DimBlue | DimMagenta | DimCyan | DimWhite => {
            dim(hex(t.ansi[color as usize - DimBlack as usize]))
        }
        normal => hex(t.ansi[normal as usize]),
    }
}

/// Color for an index of the terminal color table (0–255 indexed, 256+ named),
/// honoring OSC 4/10/11 overrides.
pub(crate) fn for_index(index: usize, overrides: &Colors) -> Rgb {
    if let Some(rgb) = overrides[index] {
        return rgb;
    }
    themes::term(|t| match index {
        0..=255 => indexed_in(t, index as u8),
        256 => hex(t.fg),
        257 => hex(t.bg),
        258 => hex(t.cursor),
        259..=266 => dim(hex(t.ansi[index - 259])),
        267 => hex(t.fg),
        _ => hex(t.dim_fg),
    })
}

fn resolve_in(t: &TermColors, color: Color, overrides: &Colors) -> Rgb {
    match color {
        Color::Spec(rgb) => rgb,
        Color::Indexed(i) => overrides[i as usize].unwrap_or_else(|| indexed_in(t, i)),
        Color::Named(n) => overrides[n as usize].unwrap_or_else(|| named_in(t, n)),
    }
}

fn foreground_in(t: &TermColors, color: Color, overrides: &Colors, dimmed: bool) -> Rgb {
    let color = match (dimmed, color) {
        (true, Color::Named(n)) => Color::Named(n.to_dim()),
        _ => color,
    };
    let rgb = resolve_in(t, color, overrides);
    match (dimmed, color) {
        (true, Color::Named(_)) => rgb,
        (true, _) => dim(rgb),
        _ => rgb,
    }
}

/// Foreground with the DIM attribute applied.
pub(crate) fn foreground(color: Color, overrides: &Colors, dimmed: bool) -> Rgb {
    if let Color::Spec(rgb) = color {
        // Truecolor needs no palette.
        return if dimmed { dim(rgb) } else { rgb };
    }
    themes::term(|t| foreground_in(t, color, overrides, dimmed))
}

/// Cell background; `None` lets the pane supply the default background.
pub(crate) fn background(color: Color, overrides: &Colors) -> Option<Rgb> {
    match color {
        Color::Named(NamedColor::Background) => None,
        Color::Spec(rgb) => Some(rgb),
        other => Some(themes::term(|t| resolve_in(t, other, overrides))),
    }
}

pub(crate) fn hsla(rgb: Rgb) -> Hsla {
    Rgba {
        r: rgb.r as f32 / 255.,
        g: rgb.g as f32 / 255.,
        b: rgb.b as f32 / 255.,
        a: 1.,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::{background, foreground_in, hex, indexed_in, named_in, resolve_in};
    use crate::shared::themes::{self, TermColors};
    use alacritty_terminal::term::color::Colors;
    use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

    fn rgb(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    #[test]
    fn named_and_indexed_colors_follow_both_terminal_palettes() {
        use NamedColor::*;

        let none = Colors::default();
        for theme in themes::load_catalog() {
            let t = TermColors::new(&theme);
            let expected = |dark, light| hex(if theme.light { light } else { dark });
            assert_eq!(named_in(&t, Foreground), expected(0xc9d1d9, 0x111827));
            assert_eq!(named_in(&t, Background), expected(0x0d1117, 0xfbfbfc));
            for (index, color, dark, light) in [
                (0, Black, 0x484f58, 0x1f2937),
                (1, Red, 0xff7b72, 0xdc2626),
                (2, Green, 0x3fb950, 0x15803d),
                (3, Yellow, 0xd29922, 0xb45309),
                (4, Blue, 0x58a6ff, 0x2563eb),
                (5, Magenta, 0xdb2777, 0xdb2777),
                (6, Cyan, 0x39c5cf, 0x0e7490),
                (7, White, 0xb1bac4, 0x4b5563),
                (8, BrightBlack, 0x6e7681, 0x6b7280),
                (9, BrightRed, 0xffa198, 0xef4444),
                (10, BrightGreen, 0x56d364, 0x16a34a),
                (11, BrightYellow, 0xe3b341, 0xd97706),
                (12, BrightBlue, 0x79c0ff, 0x3b82f6),
                (13, BrightMagenta, 0xf778ba, 0xbe185d),
                (14, BrightCyan, 0x56d4dd, 0x0891b2),
                (15, BrightWhite, 0xffffff, 0x111827),
            ] {
                for input in [Color::Named(color), Color::Indexed(index)] {
                    assert_eq!(
                        resolve_in(&t, input, &none),
                        expected(dark, light),
                        "{} {input:?}",
                        theme.name
                    );
                }
            }
        }
    }

    #[test]
    fn xterm_256_cube_and_grays() {
        for theme in themes::load_catalog() {
            let t = TermColors::new(&theme);
            assert_eq!(indexed_in(&t, 16), rgb(0, 0, 0));
            assert_eq!(indexed_in(&t, 196), rgb(255, 0, 0));
            assert_eq!(indexed_in(&t, 46), rgb(0, 255, 0));
            assert_eq!(indexed_in(&t, 21), rgb(0, 0, 255));
            assert_eq!(indexed_in(&t, 231), rgb(255, 255, 255));
            assert_eq!(indexed_in(&t, 110), rgb(135, 175, 215));
            assert_eq!(indexed_in(&t, 232), rgb(8, 8, 8));
            assert_eq!(indexed_in(&t, 255), rgb(238, 238, 238));
        }
    }

    #[test]
    fn truecolor_and_overrides() {
        let mut colors = Colors::default();
        colors[1] = Some(rgb(9, 9, 9));
        for theme in themes::load_catalog() {
            let t = TermColors::new(&theme);
            assert_eq!(
                resolve_in(&t, Color::Spec(rgb(1, 2, 3)), &colors),
                rgb(1, 2, 3)
            );
            assert_eq!(
                resolve_in(&t, Color::Named(NamedColor::Red), &colors),
                rgb(9, 9, 9)
            );
            assert_eq!(resolve_in(&t, Color::Indexed(1), &colors), rgb(9, 9, 9));
        }
    }

    #[test]
    fn default_background_is_transparent_and_dim_darkens() {
        let none = Colors::default();
        assert_eq!(
            background(Color::Named(NamedColor::Background), &none),
            None
        );
        assert_eq!(
            background(Color::Spec(rgb(1, 2, 3)), &none),
            Some(rgb(1, 2, 3))
        );
        for theme in themes::load_catalog() {
            let t = TermColors::new(&theme);
            let red = Color::Named(NamedColor::Red);
            let dimmed = foreground_in(&t, red, &none, true);
            assert!(dimmed.r < foreground_in(&t, red, &none, false).r);
            let dim_true = foreground_in(&t, Color::Spec(rgb(30, 60, 90)), &none, true);
            assert_eq!(dim_true, rgb(20, 40, 60));
        }
        assert_eq!(
            super::foreground(Color::Spec(rgb(30, 60, 90)), &none, true),
            rgb(20, 40, 60)
        );
    }
}
