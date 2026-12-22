//! BBC Shell's startup banner: the braille BuilderBot symbol and the pixel
//! "BBC Shell" wordmark, drawn as real pixels instead of terminal glyphs. The
//! symbol is the BuilderBot logo mark packed into braille cells, and the
//! wordmark is a bold italic in half-block pixels with a `▒` drop shadow;
//! palettes and `banner.json` semantics from gentle-pi
//! `extensions/startup-banner.ts`.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use gpui_kit::*;

use crate::shared::themes;

const TEXT_LOGO: &[&str] = &[
    "         ▄███████████▄       ▄███████████▄         ▄▄▄███████▄               ▄▄▄██████▄      ▄███▀                           ▄██▀   ▄███▀",
    "        ██████████████▄     ██████████████▄     ▄█████▀▀██████▒           ▄█████▀▀█████▄    ████▒▒▒                         ███▒▒▒ ████▒▒▒",
    "       ▄███▀▒▒▒▒▒▒▄███▀▒   ▄██▀▒▒▒▒▒▒▒▄███▀▒  ▄▄██▀▀▒▒▒▒▒▒████▀          ▄███▀▒▒▒▒▒▄███▀▒  ▄███▀▒ ▄▄▄           ▄▄▄        ▄██▀▒  ▄███▀▒",
    "      ████▒▒▒    ████▒▒▒  ███▒▒▒    ▄███▀▒▒▒ ████▒▒▒▒      ▒▒▒▒▒        ████▄▄▄     ▒▒▒▒▒ ████▄███████     ▄████████▄     ███▒▒▒ ████▒▒▒",
    "     ▄████████████▀▀▒▒   ▄████████████▀▒▒▒ ▄▄██▀▀▒                       ██████████▄     ▄███▀▀▀▒▒████▀  ▄▄██▀▀▒▒▒███▀   ▄██▀▒  ▄███▀▒",
    "    ████▀▀▀▀▀▀█████▄▒   ████▀▀▀▀▀▀████▄▒  ████▄▒▒▒                        ▀▀▀███████▒   ████▒▒▒▒▒████▒▒▒████▄▄▄▄▄███▄▒▒ ███▒▒▒ ████▒▒▒",
    "   ▄███▀▒▒▒▒▒▒▒▄███▀▒  ▄██▀▒▒▒▒▒▒▒▒████▀  ▄███▀▒      ▄▄▄▄          ▄▄▄▄   ▒▒▒▒▒████▀  ▄███▀▒   ▄███▀▒ ▄███████████▀▀▒ ▄██▀▒  ▄███▀▒",
    "  ████▒▒▒     ████▒▒▒ ███▒▒▒     ▄████▒▒▒▀███▄▒▒    ▄████▒▒        ▀███▄▒     ▄████▒▒▒████▒▒▒  ████▒▒▒████▒▒▒▒▒▄▄▒▒▒▒▒███▒▒▒ ████▒▒▒",
    " ▄██████████████▀▀▒  ▄██████████████▀▒▒   ██████▄▄████▀▀▒▒          ██████▄▄▄████▀▒▒ ▄███▀▒   ▄███▀▒  █████▄▄▄███▀   ▄██▀▒  ▄███▀▒",
    "████████████▀▀▒▒▒▒▒ ███████████▀▀▀▒▒▒▒    ▀▀██████▀▀▒▒▒▒▒           ▀▀███████▀▀▒▒▒▒ ████▒▒▒  ▀███▒▒▒  ▀██████▀▀▒▒▒▒ ███▒▒▒ ████▒▒▒",
    " ▒▒▒▒▒▒▒▒▒▒▒▒▒▒      ▒▒▒▒▒▒▒▒▒▒▒▒▒▒        ▒▒▒▒▒▒▒▒▒▒                ▒▒▒▒▒▒▒▒▒▒▒     ▒▒▒▒     ▒▒▒▒     ▒▒▒▒▒▒▒▒▒     ▒▒▒    ▒▒▒▒",
];

const SYMBOL: &[&str] = &[
    " ⣤⣶⣾⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣷⣶⣤⡀",
    "⣼⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣦",
    "⢹⣿⣿⣿⣿⣯⡉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠙⠻⣿⣿⣿⣿⣧",
    " ⠻⣿⣿⣿⣿⣿⣦⡀             ⢸⣿⣿⣿⣿",
    "  ⠈⠻⣿⣿⣿⣿⣿⣦⡀           ⢸⣿⣿⣿⣿",
    "    ⠈⠻⣿⣿⣿⣿⣿⣦⣀⣀⣀⣀⣀⣀⣀⣀⣀⣤⣿⣿⣿⣿⡟",
    "      ⠈⠻⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⠟⠁",
    "        ⠈⠛⠿⢿⣿⣿⣿⣿⣿⣿⣿⣿⣿⡿⠿⠛⠁",
    "",
    " ⣤⣶⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣷⣶⣤⡀",
    "⣼⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣦⡀",
    "⢹⣿⣿⣿⣿⣯⡉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠛⣿⣿⣿⣿⣧",
    " ⠻⣿⣿⣿⣿⣿⣦⡀             ⢸⣿⣿⣿⣿",
    "  ⠈⠻⣿⣿⣿⣿⣿⣦⡀           ⢸⣿⣿⣿⣿",
    "    ⠈⠻⣿⣿⣿⣿⣿⣦⣄⣀⣀⣀⣀⣀⣀⣀⣠⣴⣿⣿⣿⣿⡟",
    "      ⠈⠻⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⠟",
    "        ⠈⠛⠿⠿⣿⣿⣿⣿⣿⣿⣿⣿⣿⡿⠿⠛⠁",
];

/// Each symbol cell's shade, `0` darkest to `9` lightest: lit from the top
/// left, the cell's lightness over the base color's is
/// `0.55 + 0.075 × shade` ([`shade_factor`]).
const SYMBOL_SHADE: &[&str] = &[
    " 888888888877777777777777",
    "88888888777777777777777777",
    "888877777777777777777777766",
    " 77777777             66666",
    "  777777777           66666",
    "    77777777776666666666666",
    "      777766666666666666666",
    "        66666666666666666",
    "",
    " 666666666666666666665555",
    "666666666666666665555555555",
    "666666666666655555555555555",
    " 66666666             55555",
    "  666555555           55555",
    "    55555555555555555554444",
    "      55555555555554444444",
    "        55555555444444444",
];

/// Columns of space between the symbol and the wordmark.
const GAP: f32 = 5.0;

/// How much bigger the symbol is drawn when the wordmark is off: alone, it
/// is the whole banner and reads small at the shared cell size.
const ALONE_GROWTH: f32 = 1.35;

/// A [`SYMBOL_SHADE`] digit as a lightness multiplier.
fn shade_factor(shade: char) -> f32 {
    0.55 + 0.075 * shade.to_digit(10).unwrap_or(6) as f32
}

/// One pixel of the wordmark: half-block cells are 1×2 pixels; `▒` is the
/// darker drop shadow.
#[derive(Clone, Copy)]
struct Pixel {
    x: u16,
    y: u16,
    shadow: bool,
    /// When the pen reaches it, 0..=1 of the writing ([`pen_times`]).
    at: f32,
}

struct Art {
    logo: Vec<Pixel>,
    logo_size: (u16, u16),
    symbol: Vec<(u16, u16)>,
    /// [`shade_factor`] of each `symbol` dot, in the same order.
    symbol_shade: Vec<f32>,
    /// When each `symbol` dot appears, 0..=1 of the bloom ([`bloom_times`]).
    symbol_at: Vec<f32>,
    symbol_size: (u16, u16),
    /// The symbol's ink: `(min x, min y, max x + 1, max y + 1)` among its
    /// dots. Without the wordmark the banner draws only this box, so the
    /// symbol sits in the middle of the pane instead of off to its left.
    symbol_bounds: (u16, u16, u16, u16),
}

static ART: LazyLock<Art> = LazyLock::new(|| {
    let mut cells = Vec::new();
    let mut logo_w = 0;
    for (row, line) in TEXT_LOGO.iter().enumerate() {
        for (col, ch) in line.chars().enumerate() {
            let (x, top, bottom) = (col as u16, row as u16 * 2, row as u16 * 2 + 1);
            let pixels: &[(u16, bool)] = match ch {
                '▀' => &[(top, false)],
                '▄' => &[(bottom, false)],
                '█' => &[(top, false), (bottom, false)],
                '▒' => &[(top, true), (bottom, true)],
                _ => &[],
            };
            for &(y, shadow) in pixels {
                cells.push((x, y, shadow));
                logo_w = logo_w.max(x + 1);
            }
        }
    }
    let ink: Vec<(u16, u16)> = cells
        .iter()
        .filter(|c| !c.2)
        .map(|&(x, y, _)| (x, y))
        .collect();
    let all: Vec<(u16, u16)> = cells.iter().map(|&(x, y, _)| (x, y)).collect();
    let times = pen_times(&ink, &all);
    let mut logo: Vec<Pixel> = cells
        .iter()
        .zip(times)
        .map(|(&(x, y, shadow), at)| Pixel { x, y, shadow, at })
        .collect();
    // Shadows sit behind the ink.
    logo.sort_by_key(|p| !p.shadow);

    // Braille U+2800: bits 0-2 and 6 are the left column (rows 0-3), 3-5 and 7 the right.
    const DOTS: [(u16, u16); 8] = [
        (0, 0),
        (0, 1),
        (0, 2),
        (1, 0),
        (1, 1),
        (1, 2),
        (0, 3),
        (1, 3),
    ];
    let mut symbol = Vec::new();
    let mut symbol_shade = Vec::new();
    let mut symbol_w = 0;
    for (row, (line, shades)) in SYMBOL.iter().zip(SYMBOL_SHADE).enumerate() {
        let shades = shades.chars().chain(std::iter::repeat(' '));
        for (col, (ch, shade)) in line.chars().zip(shades).enumerate() {
            let code = ch as u32;
            if !(0x2800..=0x28FF).contains(&code) {
                continue;
            }
            let bits = code - 0x2800;
            for (bit, (dx, dy)) in DOTS.iter().enumerate() {
                if bits & (1 << bit) != 0 {
                    symbol.push((col as u16 * 2 + dx, row as u16 * 4 + dy));
                    symbol_shade.push(shade_factor(shade));
                    symbol_w = symbol_w.max(col as u16 * 2 + dx + 1);
                }
            }
        }
    }
    let symbol_size = (symbol_w, SYMBOL.len() as u16 * 4);
    let symbol_bounds = (
        symbol.iter().map(|&(x, _)| x).min().unwrap_or(0),
        symbol.iter().map(|&(_, y)| y).min().unwrap_or(0),
        symbol.iter().map(|&(x, _)| x + 1).max().unwrap_or(1),
        symbol.iter().map(|&(_, y)| y + 1).max().unwrap_or(1),
    );
    Art {
        logo,
        logo_size: (logo_w, TEXT_LOGO.len() as u16 * 2),
        symbol_at: bloom_times(&symbol, symbol_size),
        symbol,
        symbol_shade,
        symbol_size,
        symbol_bounds,
    }
});

/// How far the wordmark's italic leans: a stroke moves this many pixels
/// right per pixel up, so `x + SLANT × y` is constant along it.
const SLANT: f32 = 0.5;

/// When a pen writing the wordmark reaches each of `pixels`, 0..=1. It sweeps
/// along the italic's slant at a steady ink rate: it takes its time over the
/// letters' dense strokes, glides through thin joins, and lifts for a breath
/// over blank columns (the space between the words). `ink` sets the pace.
fn pen_times(ink: &[(u16, u16)], pixels: &[(u16, u16)]) -> Vec<f32> {
    /// Time for a column the pen only passes through.
    const TRAVEL: f32 = 2.0;
    /// Time for a blank column: the pen lifts and moves on.
    const LIFT: f32 = 12.0;
    let u = |&(x, y): &(u16, u16)| x as f32 + SLANT * y as f32;
    let columns = pixels.iter().map(u).fold(0f32, f32::max) as usize + 1;
    let mut weight = vec![0f32; columns];
    for p in ink {
        weight[u(p) as usize] += 1.0;
    }
    let first = ink.iter().map(u).fold(f32::MAX, f32::min) as usize;
    for (i, w) in weight.iter_mut().enumerate() {
        *w = if i < first {
            0.0
        } else if *w == 0.0 {
            LIFT
        } else {
            *w + TRAVEL
        };
    }
    let mut start = Vec::with_capacity(columns);
    let mut total = 0.0;
    for w in &weight {
        start.push(total);
        total += w;
    }
    pixels
        .iter()
        .map(|p| {
            let u = u(p);
            let i = u as usize;
            ((start[i] + u.fract() * weight[i]) / total).clamp(0.0, 1.0)
        })
        .collect()
}

/// Where the symbol blooms from and sways about, as a share of its size: its
/// center, between the two bars.
const HEART: (f32, f32) = (0.5, 0.5);

/// When each symbol dot appears, 0..=1: from its [`HEART`] outward, so the
/// bars grow toward their corners and the outer edges come last.
fn bloom_times(dots: &[(u16, u16)], (w, h): (u16, u16)) -> Vec<f32> {
    let (cx, cy) = (w as f32 * HEART.0, h as f32 * HEART.1);
    let dist = |&(x, y): &(u16, u16)| ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
    let far = dots.iter().map(dist).fold(1f32, f32::max);
    dots.iter().map(|d| dist(d) / far).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BannerConfig {
    /// Shows the symbol; named after `banner.json`'s `showRose`.
    pub show_rose: bool,
    pub show_text_logo: bool,
    pub palette: Palette,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Palette {
    Pink,
    Cyan,
    Yellow,
    Green,
}

impl Palette {
    /// (symbol, logo ink, logo shadow)
    fn colors(self) -> (Rgba, Rgba, Rgba) {
        let c = |r: u32, g: u32, b: u32| rgb((r << 16) | (g << 8) | b);
        match self {
            Self::Pink => (c(255, 118, 195), c(255, 118, 195), c(120, 45, 80)),
            Self::Cyan => (c(95, 210, 255), c(105, 220, 255), c(25, 80, 100)),
            Self::Yellow => (c(255, 210, 95), c(255, 215, 105), c(105, 75, 25)),
            Self::Green => (c(110, 220, 145), c(120, 230, 150), c(30, 95, 50)),
        }
    }
}

impl Default for BannerConfig {
    fn default() -> Self {
        Self {
            show_rose: true,
            show_text_logo: true,
            palette: Palette::Pink,
        }
    }
}

/// A solid theme's banner colors: the symbol blooms in `petal` (the theme's
/// accent — what `ui::petal()` reads), the wordmark is written in its
/// `fg`, and the shadow dims from the ink (like the fixed palettes: dimmer
/// and grayer than the ink). Other themes keep the palette `banner.json`
/// chose, so this only runs for solid ones.
fn solid_colors(petal: Hsla, fg: Hsla) -> (Hsla, Hsla, Hsla) {
    let shadow = Hsla {
        l: fg.l * 0.44,
        s: fg.s * 0.45,
        ..fg
    };
    (petal, fg, shadow)
}

/// `<config>/banner.json`, tolerant like the launcher's own read: missing or
/// malformed fields fall back to the defaults.
pub fn read_config(config_home: &Path) -> BannerConfig {
    let default = BannerConfig::default();
    let Ok(raw) = std::fs::read_to_string(config_home.join("banner.json")) else {
        return default;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return default;
    };
    BannerConfig {
        show_rose: value["showRose"].as_bool().unwrap_or(default.show_rose),
        show_text_logo: value["showTextLogo"]
            .as_bool()
            .unwrap_or(default.show_text_logo),
        palette: match value["color"].as_str() {
            Some("cyan") => Palette::Cyan,
            Some("yellow") => Palette::Yellow,
            Some("green") => Palette::Green,
            _ => Palette::Pink,
        },
    }
}

/// The symbol's dots (x, y in dot units) and its size, for other effects that
/// draw it (the max-effort surge).
pub fn rose() -> (&'static [(u16, u16)], (u16, u16)) {
    (&ART.symbol, ART.symbol_size)
}

/// BBC Shell's pixel symbol, `height` px tall, in `color`.
pub fn pixel_rose(height: f32, color: Hsla) -> impl IntoElement {
    let (dots, (width, rows)) = rose();
    let dot = height / rows.max(1) as f32;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let side = px((dot * 0.55).max(1.0));
            // One layer: hundreds of dots don't each take a place in the
            // window's draw order.
            window.paint_layer(|window| {
                for &(x, y) in dots {
                    let origin = point(
                        bounds.origin.x + px(x as f32 * dot),
                        bounds.origin.y + px(y as f32 * dot),
                    );
                    window.paint_quad(fill(Bounds::new(origin, size(side, side)), color));
                }
            });
        },
    )
    .w(px(width as f32 * dot))
    .h(px(height))
}

/// How long the banner takes to bloom and write itself: drive `reveal` from
/// 0 to 1 over this, linearly (the pacing is inside [`banner`]).
pub const WRITE: Duration = Duration::from_millis(2600);

/// Share of `reveal` the symbol blooms over.
const BLOOM_UNTIL: f32 = 0.5;
/// Share of `reveal` before the pen touches down.
const PEN_FROM: f32 = 0.14;
/// How long, in pen time, a fresh stroke glows like wet ink.
const WET: f32 = 0.09;
/// Pen time past the last pixel, so the final strokes dry too.
const PEN_TAIL: f32 = WET + 0.03;
/// The symbol's float while the banner writes itself: a slow rise and fall
/// (in wordmark pixels) and a sway (in radians), each with its period in
/// seconds, easing to rest from this share of `reveal` on.
const BOB: (f32, f32) = (0.9, 5.2);
const SWAY: (f32, f32) = (0.022, 7.3);
const SETTLE_FROM: f32 = 0.6;

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `color` lit toward a pale, glowing tint by `by` (0..=1).
fn lighten(color: Hsla, by: f32) -> Hsla {
    Hsla {
        l: color.l + (0.97 - color.l) * by,
        s: color.s * (1.0 - 0.35 * by),
        ..color
    }
}

/// The banner at `scale` px per wordmark pixel. With `reveal` going 0 → 1
/// over [`WRITE`], the symbol blooms from its center outward while a pen
/// writes the wordmark, each stroke glowing like wet ink before it dries and
/// its shadow settles. Meanwhile the symbol floats (it rises, sways, and a
/// glint crosses it) and comes to rest as the writing ends. Every motion
/// follows `reveal`, so a finished banner is still and asks for no frames;
/// with reduced motion the symbol doesn't float at all.
pub fn banner(config: BannerConfig, scale: f32, reveal: f32) -> impl IntoElement {
    let art = &*ART;
    // A solid theme tints the banner in its own colors; every other theme
    // keeps the palette banner.json chose (which stays read-only).
    let (symbol_base, ink, shadow) = if themes::solid() {
        // The petal is the theme's accent (the same color; the palette only
        // carries it under `accent`).
        let (petal, fg) = themes::palette(|p| (p.accent, p.fg));
        solid_colors(petal, fg)
    } else {
        let (symbol_color, ink, shadow) = config.palette.colors();
        (
            Hsla::from(symbol_color),
            Hsla::from(ink),
            Hsla::from(shadow),
        )
    };
    let logo_size = size(
        px(art.logo_size.0 as f32 * scale),
        px(art.logo_size.1 as f32 * scale),
    );
    // Laid out like a terminal banner: a cell is one wordmark pixel wide and
    // two tall, and holds 2×4 braille dots, so a dot is half a pixel; the
    // symbol then stands 17 cells to the wordmark's 11, centered.
    let dot = scale / 2.0;
    // Without the wordmark there is nothing to center the symbol against, so
    // it is drawn from its own ink and grown to fill the space it has.
    let (crop, dot) = if config.show_text_logo {
        (
            (0.0, 0.0, art.symbol_size.0 as f32, art.symbol_size.1 as f32),
            dot,
        )
    } else {
        let (x0, y0, x1, y1) = art.symbol_bounds;
        (
            (x0 as f32, y0 as f32, x1 as f32, y1 as f32),
            dot * ALONE_GROWTH,
        )
    };
    let symbol_size = size(px((crop.2 - crop.0) * dot), px((crop.3 - crop.1) * dot));
    let reveal = reveal.clamp(0.0, 1.0);

    let symbol = canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            use std::f32::consts::TAU;
            let still = cx.reduce_motion();
            let t = reveal * WRITE.as_secs_f32();
            let float = if still {
                0.0
            } else {
                1.0 - smoothstep((reveal - SETTLE_FROM) / (1.0 - SETTLE_FROM))
            };
            let bob = (t * TAU / BOB.1).sin() * BOB.0 * scale * float;
            let sway = (t * TAU / SWAY.1).sin() * SWAY.0 * float;
            let (sin, cos) = sway.sin_cos();
            // One glint sweeps the diagonal, from off one corner to past the
            // other, as the banner writes.
            let glint = reveal * 1.8 - 0.4;
            let (w, h) = (crop.2 - crop.0, crop.3 - crop.1);
            // It sways about the point it blooms from.
            let (pivot_x, pivot_y) = (w * HEART.0, h * HEART.1);
            let bloom = reveal / BLOOM_UNTIL;
            let side = px((dot * 0.55).max(1.0));
            // One layer: the symbol's dots and the wordmark's pixels are
            // thousands of quads, which each took a place in the window's
            // draw order on every frame the conversation drew.
            window.paint_layer(|window| {
                for (i, &(x, y)) in ART.symbol.iter().enumerate() {
                    let open = smoothstep((bloom - ART.symbol_at[i] * 0.75) / 0.25);
                    if open <= 0.0 {
                        continue;
                    }
                    // The canvas shows `crop` only, so dots are placed in its frame.
                    let (lx, ly) = (x as f32 - crop.0, y as f32 - crop.1);
                    // Dots spread outward as they appear.
                    let unfold = 0.82 + 0.18 * open;
                    let (dx, dy) = ((lx - pivot_x) * unfold, (ly - pivot_y) * unfold);
                    let (rx, ry) = (pivot_x + dx * cos - dy * sin, pivot_y + dx * sin + dy * cos);
                    let along = (lx / w + ly / h) * 0.5;
                    let shine = if still {
                        0.0
                    } else {
                        (1.0 - ((along - glint) / 0.12).abs()).max(0.0).powi(2) * 0.35
                    };
                    let base = Hsla {
                        l: (symbol_base.l * ART.symbol_shade[i]).min(0.95),
                        a: open,
                        ..symbol_base
                    };
                    let origin = point(
                        bounds.origin.x + px(rx * dot),
                        bounds.origin.y + px(ry * dot + bob),
                    );
                    window.paint_quad(fill(
                        Bounds::new(origin, size(side, side)),
                        lighten(base, shine),
                    ));
                }
            });
        },
    )
    .w(symbol_size.width)
    .h(symbol_size.height);

    let logo = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            // The pen eases in and out, like a hand starting and finishing a
            // signature; its pace along the word is in each pixel's `at`.
            let pen = ((reveal - PEN_FROM) / (1.0 - PEN_FROM)).clamp(0.0, 1.0);
            let pen = (0.5 - 0.5 * (pen * std::f32::consts::PI).cos()) * (1.0 + PEN_TAIL);
            let side = size(px(scale), px(scale));
            window.paint_layer(|window| {
                for p in &ART.logo {
                    let since = pen - p.at;
                    let color = if p.shadow {
                        // The shadow settles in once the ink above it has dried a little.
                        Hsla {
                            a: smoothstep((since - 0.04) / 0.07),
                            ..shadow
                        }
                    } else {
                        let wet = 1.0 - (since / WET).clamp(0.0, 1.0);
                        Hsla {
                            a: smoothstep(since / 0.02),
                            ..lighten(ink, wet * 0.75)
                        }
                    };
                    if color.a <= 0.0 {
                        continue;
                    }
                    let origin = point(
                        bounds.origin.x + px(p.x as f32 * scale),
                        bounds.origin.y + px(p.y as f32 * scale),
                    );
                    window.paint_quad(fill(Bounds::new(origin, side), color));
                }
            });
        },
    )
    .w(logo_size.width)
    .h(logo_size.height);

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(scale * GAP))
        .when(config.show_rose, |d| d.child(symbol))
        .when(config.show_text_logo, |d| d.child(logo))
}

use gpui_kit::prelude::FluentBuilder as _;

#[cfg(test)]
mod tests {
    use super::{
        ART, BannerConfig, Palette, SLANT, SYMBOL, SYMBOL_SHADE, bloom_times, pen_times,
        read_config,
    };

    #[test]
    fn pen_writes_left_to_right_and_lifts_over_blank_columns() {
        // Two strokes on one row, a blank stretch between them.
        let ink = [(0, 0), (1, 0), (2, 0), (12, 0), (13, 0)];
        let at = pen_times(&ink, &ink);
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
        assert!(at.iter().all(|t| (0.0..=1.0).contains(t)));
        // Crossing the blank takes longer than writing a pixel.
        assert!(at[3] - at[2] > 3.0 * (at[2] - at[1]), "{at:?}");

        // The real wordmark: "BBC" is done before "Shell" starts. The words
        // split along the italic's slant, where the pen sweeps.
        let along = |p: &&super::Pixel| p.x as f32 + SLANT * p.y as f32;
        let ink = || ART.logo.iter().filter(|p| !p.shadow);
        let bbc = ink().filter(|p| along(p) < 66.0);
        let shell = ink().filter(|p| along(p) > 72.0);
        let bbc_end = bbc.map(|p| p.at).fold(0f32, f32::max);
        let shell_start = shell.map(|p| p.at).fold(1f32, f32::min);
        assert!(bbc_end < shell_start, "{bbc_end} vs {shell_start}");
    }

    #[test]
    fn symbol_blooms_from_its_center_outward() {
        let dots = [(10, 10), (10, 2), (0, 0)];
        let at = bloom_times(&dots, (20, 20));
        assert!(at[0] < at[1] && at[1] < at[2], "{at:?}");
    }

    #[test]
    fn art_decodes_to_pixels() {
        let art = &*ART;
        assert_eq!(art.logo_size.1, 22);
        assert!(art.logo_size.0 > 100);
        assert!(art.logo.iter().any(|p| p.shadow) && art.logo.iter().any(|p| !p.shadow));
        // `⣿` sets all eight dots.
        assert!(art.symbol.len() > 500);
        assert_eq!(art.symbol_size.1, SYMBOL.len() as u16 * 4);
    }

    #[test]
    fn every_symbol_cell_has_a_shade() {
        assert_eq!(SYMBOL.len(), SYMBOL_SHADE.len());
        for (line, shades) in SYMBOL.iter().zip(SYMBOL_SHADE) {
            let mut shades = shades.chars().chain(std::iter::repeat(' '));
            for ch in line.chars() {
                let shade = shades.next().unwrap();
                let dots = ch != ' ' && ch != '\u{2800}';
                assert_eq!(dots, shade.is_ascii_digit(), "{line:?} at {ch:?}");
            }
        }
    }

    #[test]
    fn solid_banner_colors_bloom_the_symbol_and_dim_the_shadow_from_the_ink() {
        use gpui_kit::hsla;
        let petal = hsla(330. / 360., 0.85, 0.62, 1.);
        let fg = hsla(240. / 360., 0.03, 0.93, 1.);
        // The symbol blooms in the petal passed in, the wordmark is written
        // in the fg, and the shadow dims from the ink.
        let (symbol, ink, shadow) = super::solid_colors(petal, fg);
        assert_eq!((symbol.h, symbol.s, symbol.l), (petal.h, petal.s, petal.l));
        assert_eq!((ink.h, ink.s, ink.l), (fg.h, fg.s, fg.l));
        assert!((shadow.l - fg.l * 0.44).abs() < 1e-5);
        assert!((shadow.s - fg.s * 0.45).abs() < 1e-5);
    }

    #[test]
    fn config_falls_back_per_field() {
        let dir = std::env::temp_dir().join(format!("gs-banner-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_config(&dir), BannerConfig::default());
        std::fs::write(
            dir.join("banner.json"),
            r#"{"showRose":false,"color":"cyan"}"#,
        )
        .unwrap();
        assert_eq!(
            read_config(&dir),
            BannerConfig {
                show_rose: false,
                show_text_logo: true,
                palette: Palette::Cyan
            }
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
