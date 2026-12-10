//! Themes: the catalog (BBC Shell's two brand themes), the active choice and
//! its persistence.
//!
//! The catalog and the selection live in the [`Themes`] gpui global. Views read
//! colors through `ui::*` and the terminal through [`term`], which take no
//! `cx`, so the resolved colors of the active theme are mirrored in a
//! process-wide lock that [`select`] and [`init`] keep in step.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, RwLock};

use gentle_core::{fonts, interface_size};
use gpui_kit::{App, Global, SharedString};
use serde_json::Value;

use crate::shared::backdrop::{self, Backdrop};
use crate::shared::ui;

/// The theme used when nothing else is chosen (and the fallback for unknown names).
pub const DEFAULT_THEME: &str = "BBC Shell";

/// BBC Shell's themes: the brand kit's dark and light palettes, embedded so
/// the app always has them (there is no other theme to read).
const EMBEDDED: &[&str] = &[
    include_str!("../../themes/BBC-Shell.json"),
    include_str!("../../themes/BBC-Shell-Light.json"),
];

/// One theme, as opaque `0xRRGGBB` colors. UI roles are resolved from it by
/// `ui::Palette::new`; the terminal reads `ansi`, `fg`, `bg`, `cursor`.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub light: bool,
    /// True black that stays opaque at any transparency, so an OLED panel
    /// turns those pixels off (`ui::Palette::new` keeps every large surface black).
    pub oled: bool,
    /// Opaque surfaces at any transparency, in the theme's own colors:
    /// the theme file sets `"solid": true` (`ui::Palette::new` keeps every
    /// glass role alpha 1.0, like OLED's layers but not black).
    pub solid: bool,
    pub bg: u32,
    pub fg: u32,
    pub muted: u32,
    pub faint: u32,
    pub accent: u32,
    pub accent_active: u32,
    /// User messages, selected rows.
    pub raised: u32,
    /// The strong border.
    pub border: u32,
    /// Tool titles, headings.
    pub heading: u32,
    pub info: u32,
    pub success: u32,
    pub danger: u32,
    pub warning: u32,
    pub cursor: u32,
    pub selection: u32,
    /// Normal 0–7, bright 8–15.
    pub ansi: [u32; 16],
    /// Drawn behind the panes (app themes only).
    pub background: Option<Backdrop>,
    /// The file the theme was read from, when it has one.
    pub file: Option<PathBuf>,
}

impl Theme {
    /// The name the interface shows: BBC Shell's names are the ones it
    /// persists and matches.
    pub fn display_name(&self) -> &str {
        &self.name
    }
}

// ── Color math ─────────────────────────────────────────────────────────────

/// Linear blend of two `0xRRGGBB` colors: `t = 0` is `a`, `t = 1` is `b`.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let x = ((a >> shift) & 0xff) as f32;
        let y = ((b >> shift) & 0xff) as f32;
        ((x + (y - x) * t).round().clamp(0., 255.) as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Relative luminance (0 black … 1 white), good enough to tell light from dark.
fn luminance(c: u32) -> f32 {
    let r = ((c >> 16) & 0xff) as f32 / 255.;
    let g = ((c >> 8) & 0xff) as f32 / 255.;
    let b = (c & 0xff) as f32 / 255.;
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// xterm's default 256-color table (Pi themes may name colors by index).
fn xterm256(index: u8) -> u32 {
    const BASE: [u32; 16] = [
        0x000000, 0xcd0000, 0x00cd00, 0xcdcd00, 0x0000ee, 0xcd00cd, 0x00cdcd, 0xe5e5e5, 0x7f7f7f,
        0xff0000, 0x00ff00, 0xffff00, 0x5c5cff, 0xff00ff, 0x00ffff, 0xffffff,
    ];
    match index {
        0..=15 => BASE[index as usize],
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v as u32 * 40 };
            (level(i / 36) << 16) | (level((i / 6) % 6) << 8) | level(i % 6)
        }
        232..=255 => {
            let v = 8 + (index - 232) as u32 * 10;
            (v << 16) | (v << 8) | v
        }
    }
}

fn parse_hex(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#')?;
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok(),
        3 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            Some(((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
        }
        _ => None,
    }
}

// ── Pi theme files ─────────────────────────────────────────────────────────

/// Pi's theme format (`theme-schema.json`): `vars` of hex colors or 256-color
/// indices, and `colors` whose values are a hex color, an index, a var name, or
/// `""` (terminal default). Terminal colors are not part of the format, so the
/// ANSI table comes from ANSI-named vars when present, else from the roles.
///
/// App themes may also be in claude-desktop-themes' shape (`bg`, `text` and
/// `accent` at the top) and carry a backdrop; `file` is where the theme was
/// read from, whose folder holds the backdrop's files.
pub fn parse_pi_theme(text: &str, file: Option<&Path>) -> Option<Theme> {
    let value: Value = serde_json::from_str(text).ok()?;
    let name = value.get("name")?.as_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let vars = value.get("vars").cloned().unwrap_or(Value::Null);
    let colors = value.get("colors").cloned().unwrap_or(Value::Null);
    let export = value.get("export").cloned().unwrap_or(Value::Null);

    fn resolve(value: &Value, vars: &Value, depth: u8) -> Option<u32> {
        match value {
            Value::Number(n) => n.as_u64().filter(|i| *i < 256).map(|i| xterm256(i as u8)),
            Value::String(s) if s.starts_with('#') => parse_hex(s),
            Value::String(s) if !s.is_empty() && depth < 8 => {
                resolve(vars.get(s.as_str())?, vars, depth + 1)
            }
            _ => None,
        }
    }
    let color = |key: &str| colors.get(key).and_then(|v| resolve(v, &vars, 0));
    let var = |key: &str| vars.get(key).and_then(|v| resolve(v, &vars, 0));
    let top = |key: &str| value.get(key).and_then(|v| resolve(v, &vars, 0));

    let fg_guess = color("text").or_else(|| top("text"));
    let bg = export
        .get("pageBg")
        .and_then(|v| resolve(v, &vars, 0))
        .or_else(|| var("bg"))
        .or_else(|| top("bg"));
    let light = match (bg, fg_guess) {
        (Some(bg), _) => luminance(bg) > 0.5,
        (None, Some(fg)) => luminance(fg) < 0.5,
        (None, None) => false,
    };
    let bg = bg.unwrap_or(if light { 0xffffff } else { 0x0e0e11 });
    let fg = fg_guess.unwrap_or(if light { 0x1f2328 } else { 0xe6e6e6 });
    let muted = color("muted").unwrap_or_else(|| mix(fg, bg, 0.35));
    let faint = color("dim").unwrap_or_else(|| mix(fg, bg, 0.55));
    let accent = color("accent").or_else(|| top("accent")).unwrap_or(fg);
    let accent_active = color("borderAccent")
        .filter(|c| *c != accent)
        .unwrap_or_else(|| mix(accent, fg, 0.3));
    let success = color("success").unwrap_or(0x8ccf7e);
    let danger = color("error").unwrap_or(0xe06c75);
    let warning = color("warning").unwrap_or(0xe5c07b);
    let keyword = color("syntaxKeyword").unwrap_or(accent);
    let operator = color("syntaxOperator").unwrap_or(muted);

    let mut ansi = derived_ansi(
        light,
        bg,
        fg,
        faint,
        danger,
        success,
        warning,
        color("syntaxFunction").unwrap_or(accent),
        keyword,
        operator,
    );
    const ANSI_VARS: [&str; 8] = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    for (i, base) in ANSI_VARS.iter().enumerate() {
        if let Some(c) = var(base) {
            ansi[i] = c;
        }
        let capitalized = format!("{}{}", base[..1].to_uppercase(), &base[1..]);
        if let Some(c) = var(&format!("bright{capitalized}")) {
            ansi[i + 8] = c;
        }
    }
    if let Some(c) = var("purple") {
        ansi[5] = c;
    }
    if let Some(table) = gentle_ansi(name) {
        ansi = table;
    }
    let info = var("blue").unwrap_or_else(|| color("syntaxFunction").unwrap_or(ansi[4]));

    // A theme file may carry a backdrop (the animated-background engine); no
    // shipped theme does, but an agent's or a person's own file can.
    let background = backdrop::model::parse(&value, file.and_then(Path::parent), |v| {
        resolve(v, &vars, 0)
    });

    Some(Theme {
        name: name.to_string(),
        light,
        oled: false,
        solid: value.get("solid").and_then(Value::as_bool).unwrap_or(false),
        bg,
        fg,
        muted,
        faint,
        accent,
        accent_active,
        raised: color("userMessageBg").unwrap_or_else(|| mix(bg, accent, 0.14)),
        border: color("border").unwrap_or_else(|| mix(bg, fg, 0.25)),
        heading: color("toolTitle")
            .or_else(|| color("mdHeading"))
            .unwrap_or(warning),
        info,
        success,
        danger,
        warning,
        cursor: accent_active,
        selection: color("selectedBg").unwrap_or_else(|| mix(bg, accent, 0.25)),
        ansi,
        background,
        file: file.map(Path::to_path_buf),
    })
}

/// A 16-color table from a theme's roles.
#[allow(clippy::too_many_arguments)]
fn derived_ansi(
    light: bool,
    bg: u32,
    fg: u32,
    faint: u32,
    red: u32,
    green: u32,
    yellow: u32,
    blue: u32,
    magenta: u32,
    cyan: u32,
) -> [u32; 16] {
    let (black, white) = if light {
        (mix(fg, bg, 0.1), mix(bg, fg, 0.25))
    } else {
        (mix(bg, fg, 0.12), mix(fg, bg, 0.05))
    };
    let bright = |c: u32| {
        if light {
            mix(c, 0x000000, 0.15)
        } else {
            mix(c, 0xffffff, 0.25)
        }
    };
    [
        black,
        red,
        green,
        yellow,
        blue,
        magenta,
        cyan,
        white,
        faint,
        bright(red),
        bright(green),
        bright(yellow),
        bright(blue),
        bright(magenta),
        bright(cyan),
        if light { fg } else { 0xffffff },
    ]
}

/// Hand-tuned terminal tables for BBC Shell's themes.
fn gentle_ansi(name: &str) -> Option<[u32; 16]> {
    Some(match name {
        "BBC Shell" => [
            0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xdb2777, 0x39c5cf, 0xb1bac4,
            0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xf778ba, 0x56d4dd, 0xffffff,
        ],
        "BBC Shell Light" => [
            0x1f2937, 0xdc2626, 0x15803d, 0xb45309, 0x2563eb, 0xdb2777, 0x0e7490, 0x4b5563,
            0x6b7280, 0xef4444, 0x16a34a, 0xd97706, 0x3b82f6, 0xbe185d, 0x0891b2, 0x111827,
        ],
        _ => return None,
    })
}

// ── Catalog and selection ──────────────────────────────────────────────────

fn embedded_themes() -> Vec<Theme> {
    EMBEDDED
        .iter()
        .map(|text| parse_pi_theme(text, None).expect("embedded BBC Shell theme parses"))
        .collect()
}

/// The whole catalog: BBC Shell's two themes. There is no other source, so a
/// name that is not one of them is not a theme.
pub fn load_catalog() -> Vec<Theme> {
    embedded_themes()
}

/// The app's themes folder, where the app keeps the backdrops' preview pictures
/// and a theme's scene error (`shared::backdrop`). No theme is read from it.
pub fn app_themes_dir() -> Option<PathBuf> {
    super::data_dir::app().map(|dir| dir.join("themes"))
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Persisted choice, then Pi's `settings.json` `theme`, then [`DEFAULT_THEME`];
/// a name the catalog doesn't have falls through to the next.
pub fn pick_default(catalog: &[Theme], persisted: Option<&str>, pi: Option<&str>) -> usize {
    [persisted, pi, Some(DEFAULT_THEME)]
        .into_iter()
        .flatten()
        .find_map(|name| catalog.iter().position(|t| same_name(&t.name, name)))
        .unwrap_or(0)
}

/// `<app data dir>/settings.json` (`shared::data_dir`).
pub fn store_path() -> Option<PathBuf> {
    super::data_dir::app().map(|dir| dir.join("settings.json"))
}

fn read_settings(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn read_theme_key(path: &Path) -> Option<String> {
    let value = read_settings(path)?;
    let name = value.get("theme")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// The persisted choice in the app's settings file.
pub fn read_persisted(path: &Path) -> Option<String> {
    read_theme_key(path)
}

/// The persisted Appearance sliders. Each key is read on its own and
/// clamped to 0–1; a missing or unreadable one (a settings file from
/// before the slider existed) takes its default.
pub fn read_glass(path: &Path) -> Glass {
    let settings = read_settings(path);
    let key = |name: &str, default: f32| {
        settings
            .as_ref()
            .and_then(|s| s.get(name)?.as_f64())
            .map_or(default, |v| (v as f32).clamp(0., 1.))
    };
    let d = Glass::DEFAULT;
    Glass {
        transparency: key(Glass::TRANSPARENCY, d.transparency),
        blur: key(Glass::BLUR, d.blur),
        opacity: key(Glass::OPACITY, d.opacity),
    }
}

/// The persisted interface size in percent (`interfaceScale` holds the
/// factor, `1.25` for 125 %), rounded and kept in range.
pub fn read_interface_size(path: &Path) -> Option<u16> {
    interface_size::from_factor(read_key(path, "interfaceScale")?.as_f64()?)
}

/// Pi's `settings.json` `theme` in the agent dir.
pub fn read_pi_setting(agent: &Path) -> Option<String> {
    read_theme_key(&agent.join("settings.json"))
}

/// `key` of the app's settings file, if the file and the key exist.
pub(crate) fn read_key(path: &Path, key: &str) -> Option<Value> {
    read_settings(path)?.get(key).cloned()
}

/// The settings file's keys, to change some and write it back: none when the
/// file doesn't exist yet, an error when it exists but can't be read or isn't
/// a JSON object, so a save never replaces settings it couldn't read.
fn settings_to_update(path: &Path) -> std::io::Result<serde_json::Map<String, Value>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(err) => return Err(err),
    };
    match serde_json::from_str(&text) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} isn't a JSON object", path.display()),
        )),
        Err(err) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{}: {err}", path.display()),
        )),
    }
}

/// Write the settings file through a temporary file and a rename, so a crash
/// mid-write leaves the old file whole.
fn write_settings(path: &Path, object: serde_json::Map<String, Value>) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let text =
        serde_json::to_string_pretty(&Value::Object(object)).map_err(std::io::Error::other)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let temp = dir.join(format!("settings.json.{}-{nanos}.tmp", std::process::id()));
    let written = std::fs::write(&temp, text + "\n").and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// Set `key` in the app's settings file, keeping every other key.
pub(crate) fn write_key(path: &Path, key: &str, new: Value) -> std::io::Result<()> {
    write_keys(path, [(key, new)])
}

/// Set several keys in the app's settings file in one write, keeping every
/// other key.
fn write_keys<'a>(
    path: &Path,
    keys: impl IntoIterator<Item = (&'a str, Value)>,
) -> std::io::Result<()> {
    let mut object = settings_to_update(path)?;
    for (key, new) in keys {
        object.insert(key.to_string(), new);
    }
    write_settings(path, object)
}

/// Set `theme` in the app's settings file, keeping every other key.
pub fn write_persisted(path: &Path, name: &str) -> std::io::Result<()> {
    write_key(path, "theme", Value::String(name.to_string()))
}

/// Set the three Appearance sliders in the app's settings file, keeping
/// every other key.
pub fn write_glass(path: &Path, glass: Glass) -> std::io::Result<()> {
    // Two decimals: the sliders' step, and no float noise in the file.
    let rounded = |v: f32| Value::from((f64::from(v.clamp(0., 1.)) * 100.).round() / 100.);
    write_keys(
        path,
        [
            (Glass::TRANSPARENCY, rounded(glass.transparency)),
            (Glass::BLUR, rounded(glass.blur)),
            (Glass::OPACITY, rounded(glass.opacity)),
        ],
    )
}

/// Set `interfaceScale` (the factor) in the app's settings file, keeping
/// every other key.
pub fn write_interface_size(path: &Path, percent: u16) -> std::io::Result<()> {
    write_key(
        path,
        "interfaceScale",
        Value::from(interface_size::factor(percent)),
    )
}

/// A font the user can choose; each has its own `settings.json` key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontSlot {
    /// Text of the interface.
    Interface,
    /// Monospace text of the interface: cards, editor, diffs.
    Code,
    /// Terminal panes; follows the code font when unset.
    Terminal,
}

impl FontSlot {
    pub const ALL: [FontSlot; 3] = [FontSlot::Interface, FontSlot::Code, FontSlot::Terminal];
    /// Whether the slot has a size of its own. The interface has none: its
    /// text follows Interface size (the zoom), which also sets the rem.
    pub fn has_size(self) -> bool {
        self != FontSlot::Interface
    }

    /// The key in the app's settings file.
    pub fn key(self) -> &'static str {
        match self {
            FontSlot::Interface => "interfaceFont",
            FontSlot::Code => "codeFont",
            FontSlot::Terminal => "terminalFont",
        }
    }

    /// The key of the slot's size in the app's settings file. The
    /// interface's is legacy: never read, and removed on the next write.
    pub fn size_key(self) -> &'static str {
        match self {
            FontSlot::Interface => "interfaceFontSize",
            FontSlot::Code => "codeFontSize",
            FontSlot::Terminal => "terminalFontSize",
        }
    }

    /// The size, in px at 100 % zoom, the app used before sizes were chosen;
    /// the interface's is the rem at 100 %, and never changes.
    pub fn default_size(self) -> f32 {
        match self {
            FontSlot::Interface => fonts::DEFAULT_INTERFACE_SIZE,
            FontSlot::Code => fonts::DEFAULT_CODE_SIZE,
            FontSlot::Terminal => fonts::DEFAULT_TERMINAL_SIZE,
        }
    }
}

/// The persisted family for `slot`, trimmed; absent, blank or not a string
/// is the default.
pub fn read_font(path: &Path, slot: FontSlot) -> Option<String> {
    match read_key(path, slot.key())? {
        Value::String(name) => fonts::normalize(&name),
        _ => None,
    }
}

/// The persisted families and sizes (families not yet checked against the
/// installed ones); invalid values are the defaults.
pub fn read_fonts(path: &Path) -> Fonts {
    let mut fonts = Fonts::default();
    for slot in FontSlot::ALL {
        fonts.set(slot, read_font(path, slot).map(SharedString::from));
        if !slot.has_size() {
            continue;
        }
        let size = read_key(path, slot.size_key())
            .and_then(|v| v.as_f64())
            .and_then(fonts::normalize_size)
            .unwrap_or_else(|| slot.default_size());
        fonts.set_size(slot, size);
    }
    fonts
}

/// Write every font family and size in one read-modify-write, keeping every
/// other key. Defaults remove their keys, and so does the interface's
/// legacy size (it has no size of its own).
pub fn write_fonts(path: &Path, fonts: &Fonts) -> std::io::Result<()> {
    let mut object = settings_to_update(path)?;
    for slot in FontSlot::ALL {
        match fonts.get(slot).and_then(|f| fonts::normalize(f)) {
            Some(name) => object.insert(slot.key().to_string(), Value::String(name)),
            None => object.remove(slot.key()),
        };
        match fonts
            .size_ref(slot)
            .and_then(|s| fonts::normalize_size(f64::from(s)))
        {
            Some(size) => object.insert(slot.size_key().to_string(), Value::from(size)),
            None => object.remove(slot.size_key()),
        };
    }
    write_settings(path, object)
}

// ── Active theme ───────────────────────────────────────────────────────────

/// The terminal's view of the active theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermColors {
    pub ansi: [u32; 16],
    pub fg: u32,
    pub bg: u32,
    pub dim_fg: u32,
    pub cursor: u32,
}

impl TermColors {
    pub fn new(theme: &Theme) -> Self {
        Self {
            ansi: theme.ansi,
            fg: theme.fg,
            bg: theme.bg,
            dim_fg: theme.muted,
            cursor: theme.cursor,
        }
    }
}

struct Resolved {
    palette: ui::Palette,
    term: TermColors,
    /// The theme's `solid` flag, for effects that follow the theme (the
    /// start banner tints itself in solid themes).
    solid: bool,
    /// Nothing shows through the window ([`gentle_core::glass::opaque`]):
    /// [`window_background`].
    opaque: bool,
}

impl Resolved {
    fn new(theme: &Theme, glass: Glass) -> Self {
        Self {
            palette: ui::Palette::new(theme, glass),
            term: TermColors::new(theme),
            solid: theme.solid,
            opaque: gentle_core::glass::opaque(
                theme.solid || theme.oled,
                glass.transparency.clamp(0., 1.),
                cfg!(target_os = "windows"),
            ),
        }
    }
}

/// Window transparency until the user moves the slider: clear enough for the
/// desktop blur to show through every pane, as in Tern. Linux compositors
/// rarely blur behind a window (GPUI's X11 backend never does, Wayland only
/// with a blur protocol), so the desktop would read through sharp: there the
/// glass starts nearly solid.
pub const DEFAULT_TRANSPARENCY: f32 = if cfg!(target_os = "linux") { 0.15 } else { 0.6 };

/// The Appearance sliders, each 0–1 (shown as 0–100 %).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    /// How much shows through the glass: the chrome (title bar, the gaps
    /// between panes) and the text areas alike (`ui::Palette::new`).
    pub transparency: f32,
    /// How soft the theme's own background picture is (`backdrop`): 0 is
    /// sharp. Themes without a picture or scene have nothing to blur.
    pub blur: f32,
    /// How opaque the areas that always hold text are, from Transparency's
    /// glass (0) to opaque (1).
    pub opacity: f32,
}

impl Glass {
    pub const TRANSPARENCY: &str = "transparency";
    pub const BLUR: &str = "blur";
    pub const OPACITY: &str = "opacity";

    /// Out of the box: Opacity adds nothing, so the panes are as clear as
    /// Transparency says; the theme's picture stays as its author drew it.
    pub const DEFAULT: Self = Self {
        transparency: DEFAULT_TRANSPARENCY,
        blur: 0.,
        opacity: 0.,
    };
}

/// The resolved active theme; [`DEFAULT_THEME`] until [`init`] runs.
static ACTIVE: LazyLock<RwLock<Resolved>> = LazyLock::new(|| {
    let default = embedded_themes()
        .into_iter()
        .find(|t| t.name == DEFAULT_THEME)
        .expect("the default theme is embedded");
    RwLock::new(Resolved::new(&default, Glass::DEFAULT))
});

/// Read the active UI palette.
pub fn palette<R>(read: impl FnOnce(&ui::Palette) -> R) -> R {
    let active = ACTIVE.read().unwrap_or_else(|e| e.into_inner());
    read(&active.palette)
}

/// Read the active terminal colors.
pub fn term<R>(read: impl FnOnce(&TermColors) -> R) -> R {
    let active = ACTIVE.read().unwrap_or_else(|e| e.into_inner());
    read(&active.term)
}

/// Whether the active theme renders solid, non-glass surfaces (`"solid":
/// true` in its file).
pub fn solid() -> bool {
    let active = ACTIVE.read().unwrap_or_else(|e| e.into_inner());
    active.solid
}

/// The system backdrop the app's windows ask for: Windows' acrylic blur
/// only while something shows through the window
/// ([`gentle_core::glass::opaque`]), since it makes dragging the window
/// lag; the blur everywhere else.
pub fn window_background() -> gpui_kit::WindowBackgroundAppearance {
    let opaque = ACTIVE.read().unwrap_or_else(|e| e.into_inner()).opaque;
    if cfg!(target_os = "windows") && opaque {
        gpui_kit::WindowBackgroundAppearance::Opaque
    } else {
        gpui_kit::WindowBackgroundAppearance::Blurred
    }
}

fn install(theme: &Theme, glass: Glass) {
    *ACTIVE.write().unwrap_or_else(|e| e.into_inner()) = Resolved::new(theme, glass);
}

/// The catalog, the active theme, the Appearance sliders and the interface
/// size, for pickers.
pub struct Themes {
    pub catalog: Vec<Theme>,
    pub active: usize,
    pub glass: Glass,
    /// The interface size in percent (`gentle_core::interface_size`).
    pub interface_size: u16,
    /// The fonts in use: only families that are installed.
    pub fonts: Fonts,
}

/// The effective font choices; `None` is the default of each surface.
/// Family and size are independent per slot: only the terminal *family*
/// follows the code font when unset, never its size.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Fonts {
    pub interface: Option<SharedString>,
    pub code: Option<SharedString>,
    pub terminal: Option<SharedString>,
    /// Sizes in px at 100 % zoom; `None` is the slot's default. The
    /// interface has no size of its own (see [`FontSlot::has_size`]).
    pub code_size: Option<f32>,
    pub terminal_size: Option<f32>,
}

impl Fonts {
    pub fn get(&self, slot: FontSlot) -> Option<&SharedString> {
        match slot {
            FontSlot::Interface => self.interface.as_ref(),
            FontSlot::Code => self.code.as_ref(),
            FontSlot::Terminal => self.terminal.as_ref(),
        }
    }

    /// Choose the family of `slot`; `None` is the default.
    pub fn set(&mut self, slot: FontSlot, family: Option<SharedString>) {
        *self.slot_mut(slot) = family;
    }

    /// The terminal family: its own, else the code font's.
    pub fn terminal_family(&self) -> Option<&SharedString> {
        self.terminal.as_ref().or(self.code.as_ref())
    }

    /// The size of `slot` in px at 100 % zoom (its default when unset).
    pub fn size(&self, slot: FontSlot) -> f32 {
        self.size_ref(slot).unwrap_or_else(|| slot.default_size())
    }

    /// Choose the size of `slot`. Out-of-range sizes clamp to the limits;
    /// NaN and the slot's default size both mean the default. The interface
    /// has no size of its own, so it ignores this.
    pub fn set_size(&mut self, slot: FontSlot, size: f32) {
        let size = fonts::clamp_size(f64::from(size)).filter(|s| *s != slot.default_size());
        if let Some(stored) = self.size_mut(slot) {
            *stored = size;
        }
    }

    fn size_ref(&self, slot: FontSlot) -> Option<f32> {
        match slot {
            FontSlot::Interface => None,
            FontSlot::Code => self.code_size,
            FontSlot::Terminal => self.terminal_size,
        }
    }

    fn size_mut(&mut self, slot: FontSlot) -> Option<&mut Option<f32>> {
        match slot {
            FontSlot::Interface => None,
            FontSlot::Code => Some(&mut self.code_size),
            FontSlot::Terminal => Some(&mut self.terminal_size),
        }
    }

    fn slot_mut(&mut self, slot: FontSlot) -> &mut Option<SharedString> {
        match slot {
            FontSlot::Interface => &mut self.interface,
            FontSlot::Code => &mut self.code,
            FontSlot::Terminal => &mut self.terminal,
        }
    }
}

impl Global for Themes {}

impl Themes {
    pub fn active_theme(&self) -> &Theme {
        &self.catalog[self.active]
    }
}

/// Load the catalog, pick the starting theme and apply it.
pub fn init(cx: &mut App) {
    let agent = pi_rpc::resolve_homes().agent;
    let store = store_path();
    let persisted = store.as_deref().and_then(read_persisted);
    let glass = store.as_deref().map_or(Glass::DEFAULT, read_glass);
    let interface_size = store
        .as_deref()
        .and_then(read_interface_size)
        .unwrap_or(interface_size::DEFAULT);
    let mut chosen = store.as_deref().map(read_fonts).unwrap_or_default();
    let mut names = None;
    for slot in FontSlot::ALL {
        if let Some(stored) = chosen.get(slot).cloned() {
            let names = names.get_or_insert_with(|| cx.text_system().all_font_names());
            let found =
                fonts::installed(&stored, names).map(|name| SharedString::from(name.to_string()));
            chosen.set(slot, found);
        }
    }
    let pi = read_pi_setting(&agent);
    let catalog = load_catalog();
    let active = pick_default(&catalog, persisted.as_deref(), pi.as_deref());
    install(&catalog[active], glass);
    cx.set_global(Themes {
        catalog,
        active,
        glass,
        interface_size,
        fonts: chosen,
    });
    ui::apply_theme(cx);
    backdrop::init(cx);
}

/// Apply the catalog theme at `index` everywhere and persist the choice.
pub fn select(index: usize, cx: &mut App) {
    let themes = cx.global_mut::<Themes>();
    let Some(theme) = themes.catalog.get(index).cloned() else {
        return;
    };
    themes.active = index;
    let glass = themes.glass;
    install(&theme, glass);
    ui::apply_theme(cx);
    cx.refresh_windows();
    if let Some(path) = store_path() {
        let name = theme.name.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = write_persisted(&path, &name);
            })
            .detach();
    }
}

/// Apply the Appearance sliders to every window (re-tinting the glass and
/// re-blurring the theme's picture); `persist` writes them to the settings
/// file (the sliders persist on release, not on every drag).
pub fn set_glass(glass: Glass, persist: bool, cx: &mut App) {
    let glass = Glass {
        transparency: glass.transparency.clamp(0., 1.),
        blur: glass.blur.clamp(0., 1.),
        opacity: glass.opacity.clamp(0., 1.),
    };
    let themes = cx.global_mut::<Themes>();
    let before = themes.glass;
    themes.glass = glass;
    // Blur only changes the backdrop, not the palette.
    if (before.transparency, before.opacity) != (glass.transparency, glass.opacity) {
        let theme = themes.active_theme().clone();
        install(&theme, glass);
        ui::apply_theme(cx);
    }
    cx.refresh_windows();
    if persist && let Some(path) = store_path() {
        cx.background_executor()
            .spawn(async move {
                let _ = write_glass(&path, glass);
            })
            .detach();
    }
}

/// Resize the interface in every window to `percent` (kept in range) and
/// persist it: `ui::apply_theme` turns it into the rem size.
pub fn set_interface_size(percent: u16, cx: &mut App) {
    let percent = interface_size::clamp(percent);
    let themes = cx.global_mut::<Themes>();
    if themes.interface_size == percent {
        return;
    }
    themes.interface_size = percent;
    ui::apply_theme(cx);
    cx.refresh_windows();
    if let Some(path) = store_path() {
        cx.background_executor()
            .spawn(async move {
                let _ = write_interface_size(&path, percent);
            })
            .detach();
    }
}

/// Serial of the latest `apply_fonts`; a queued write that is no longer the
/// latest is skipped, since the newer one carries the complete state.
static FONTS_WRITE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static FONTS_WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Apply `fonts` to the whole app and persist them: one global refresh and
/// one grouped write, however many slots changed. A no-op when nothing
/// changed. The caller passes only installed families.
pub fn apply_fonts(fonts: Fonts, cx: &mut App) {
    use std::sync::atomic::Ordering;
    let themes = cx.global_mut::<Themes>();
    if themes.fonts == fonts {
        return;
    }
    themes.fonts = fonts.clone();
    ui::apply_theme(cx);
    cx.refresh_windows();
    if let Some(path) = store_path() {
        let serial = FONTS_WRITE.fetch_add(1, Ordering::SeqCst) + 1;
        cx.background_executor()
            .spawn(async move {
                let _guard = FONTS_WRITING.lock().unwrap_or_else(|e| e.into_inner());
                if FONTS_WRITE.load(Ordering::SeqCst) == serial {
                    let _ = write_fonts(&path, &fonts);
                }
            })
            .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "gentle-themes-{name}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_the_bbc_shell_themes() {
        let dark = parse_pi_theme(EMBEDDED[0], None).unwrap();
        assert_eq!(dark.name, "BBC Shell");
        assert!(dark.solid);
        assert!(!dark.light);
        assert_eq!(dark.bg, 0x0d1117);
        assert_eq!(dark.fg, 0xc9d1d9);
        assert_eq!(dark.muted, 0xb1bac4);
        assert_eq!(dark.faint, 0x8b949e);
        assert_eq!(dark.accent, 0xf778ba);
        assert_eq!(dark.accent_active, 0xdb2777);
        assert_eq!(dark.raised, 0x21262d);
        assert_eq!(dark.border, 0x30363d);
        assert_eq!(dark.heading, 0xc9d1d9);
        assert_eq!(dark.success, 0x3fb950);
        assert_eq!(dark.warning, 0xd29922);
        assert_eq!(dark.danger, 0xff7b72);
        assert_eq!(dark.selection, 0x36152a);
        assert_eq!(dark.info, 0x58a6ff);
        assert_eq!(dark.ansi, gentle_ansi("BBC Shell").unwrap());

        let light = parse_pi_theme(EMBEDDED[1], None).unwrap();
        assert_eq!(light.name, "BBC Shell Light");
        assert!(light.solid);
        assert!(light.light);
        assert_eq!(light.bg, 0xfbfbfc);
        assert_eq!(light.fg, 0x111827);
        assert_eq!(light.muted, 0x5d6167);
        assert_eq!(light.faint, 0x6b7280);
        assert_eq!(light.accent, 0xdb2777);
        assert_eq!(light.accent_active, 0x831843);
        assert_eq!(light.raised, 0xf3f4f6);
        assert_eq!(light.border, 0xe8eaed);
        assert_eq!(light.heading, 0x111827);
        assert_eq!(light.success, 0x16a34a);
        assert_eq!(light.warning, 0xd97706);
        assert_eq!(light.danger, 0xdc2626);
        assert_eq!(light.selection, 0xfce7f3);
        assert_eq!(light.info, 0x2563eb);
        assert_eq!(light.ansi, gentle_ansi("BBC Shell Light").unwrap());

        // Both show under "BBC Shell" exactly once, and the dark one is the default.
        let catalog = load_catalog();
        for name in ["BBC Shell", "BBC Shell Light"] {
            assert_eq!(
                catalog.iter().filter(|t| t.name == name).count(),
                1,
                "{name} should appear once"
            );
        }
        assert_eq!(DEFAULT_THEME, "BBC Shell");
        assert_eq!(
            catalog[pick_default(&catalog, None, None)].name,
            "BBC Shell"
        );
    }

    #[test]
    fn parses_indices_hex_and_ansi_vars() {
        let text = r##"{
            "name": "Mine",
            "vars": { "base": "#ffffff", "red": "#aa0000", "brightRed": 196, "ink": "base" },
            "colors": { "text": 16, "accent": "#0af", "muted": "", "error": "red" },
            "export": { "pageBg": "ink" }
        }"##;
        let theme = parse_pi_theme(text, None).unwrap();
        assert!(theme.light);
        assert_eq!(theme.bg, 0xffffff);
        assert_eq!(theme.fg, 0x000000);
        assert_eq!(theme.accent, 0x00aaff);
        assert_eq!(theme.danger, 0xaa0000);
        assert_eq!(theme.ansi[1], 0xaa0000);
        assert_eq!(theme.ansi[9], 0xff0000);
        assert!(parse_pi_theme("{\"vars\":{}}", None).is_none());
        assert!(parse_pi_theme("not json", None).is_none());
    }

    #[test]
    fn the_catalog_is_only_the_bbc_shell_themes_and_other_names_fall_back() {
        let catalog = load_catalog();
        assert_eq!(
            catalog.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["BBC Shell", "BBC Shell Light"]
        );
        let dir = scratch("only-bbc");
        let store = dir.join("settings.json");
        for gone in ["BuilderBot Cloud", "Gentleman-Cute", "Nord"] {
            write_persisted(&store, gone).unwrap();
            let persisted = read_persisted(&store);
            let at = pick_default(&catalog, persisted.as_deref(), Some(gone));
            assert_eq!(catalog[at].name, "BBC Shell", "persisted {gone}");
            let at = pick_default(&catalog, None, Some(gone));
            assert_eq!(catalog[at].name, "BBC Shell", "Pi's {gone}");
        }
        write_persisted(&store, "BBC Shell Light").unwrap();
        let persisted = read_persisted(&store);
        let at = pick_default(&catalog, persisted.as_deref(), Some("Nord"));
        assert_eq!(catalog[at].name, "BBC Shell Light");
        let at = pick_default(&catalog, Some("Gone"), Some("bbc shell light"));
        assert_eq!(catalog[at].name, "BBC Shell Light");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn persisting_keeps_other_keys() {
        let dir = scratch("persist");
        let path = dir.join("nested").join("settings.json");
        write_persisted(&path, "Nord").unwrap();
        assert_eq!(read_persisted(&path).as_deref(), Some("Nord"));
        std::fs::write(&path, r#"{"keep": 1, "theme": "Nord"}"#).unwrap();
        write_persisted(&path, "Dracula").unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["keep"], 1);
        assert_eq!(value["theme"], "Dracula");
        // Theme and the Appearance sliders share the file without clobbering
        // each other.
        let glass = Glass {
            transparency: 0.456_7,
            blur: 0.3,
            opacity: 0.8,
        };
        write_glass(&path, glass).unwrap();
        write_persisted(&path, "Nord").unwrap();
        assert_eq!(read_persisted(&path).as_deref(), Some("Nord"));
        let read = read_glass(&path);
        assert_eq!(
            (read.transparency, read.blur, read.opacity),
            (0.46, 0.3, 0.8)
        );
        // Out-of-range values clamp; a file from before Blur and Opacity
        // existed keeps its transparency and takes their defaults.
        std::fs::write(&path, r#"{"transparency": 7}"#).unwrap();
        let read = read_glass(&path);
        assert_eq!(read.transparency, 1.);
        assert_eq!(
            (read.blur, read.opacity),
            (Glass::DEFAULT.blur, Glass::DEFAULT.opacity)
        );
        assert_eq!(read_glass(&dir.join("missing.json")), Glass::DEFAULT);
        // The interface size shares it too, stored as a factor.
        assert_eq!(read_interface_size(&path), None);
        write_interface_size(&path, 125).unwrap();
        assert_eq!(read_glass(&path).transparency, 1.);
        assert_eq!(read_interface_size(&path), Some(125));
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["interfaceScale"], 1.25);
        std::fs::write(&path, r#"{"interfaceScale": "big"}"#).unwrap();
        assert_eq!(read_interface_size(&path), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A settings file that doesn't parse (a hand edit with a trailing comma)
    /// is left as it is: the save fails instead of replacing every setting
    /// with the one being written.
    #[test]
    fn saving_a_setting_leaves_a_settings_file_that_does_not_parse() {
        let dir = scratch("unparseable");
        let path = dir.join("settings.json");
        let before = "{\n  \"theme\": \"Clay\",\n  \"onboarding\": {\"done\": true},\n}\n";
        std::fs::write(&path, before).unwrap();

        let glass = Glass {
            transparency: 0.5,
            blur: 0.5,
            opacity: 0.5,
        };
        assert!(write_glass(&path, glass).is_err());
        assert!(write_fonts(&path, &Fonts::default()).is_err());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Valid JSON that isn't an object is left as it is too.
    #[test]
    fn saving_a_setting_leaves_a_settings_file_that_is_not_an_object() {
        let dir = scratch("not-object");
        let path = dir.join("settings.json");
        std::fs::write(&path, "[\"theme\"]\n").unwrap();

        assert!(write_persisted(&path, "Nord").is_err());

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[\"theme\"]\n");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A save leaves no temporary file next to the settings.
    #[test]
    fn saving_a_setting_leaves_only_the_settings_file() {
        let dir = scratch("only-settings");
        let path = dir.join("settings.json");
        write_persisted(&path, "Nord").unwrap();
        write_fonts(&path, &Fonts::default()).unwrap();

        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.json"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn fonts_roundtrip_through_one_grouped_write_keeping_other_keys() {
        let dir = scratch("fonts-group");
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"theme": "cute", "codeFontSize": 99}"#).unwrap();
        let mut fonts = Fonts::default();
        fonts.set(FontSlot::Code, Some("Fira Code".into()));
        fonts.set_size(FontSlot::Code, 15.);
        fonts.set_size(FontSlot::Terminal, 11.5);
        write_fonts(&path, &fonts).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["theme"], "cute");
        assert_eq!(value["codeFont"], "Fira Code");
        assert_eq!(value["codeFontSize"], 15.0);
        assert_eq!(value["terminalFontSize"], 11.5);
        assert!(value.get("interfaceFontSize").is_none());
        assert!(value.get("interfaceFont").is_none());
        let back = read_fonts(&path);
        assert_eq!(back.size(FontSlot::Code), 15.);
        assert_eq!(back.size(FontSlot::Terminal), 11.5);
        assert_eq!(
            back.get(FontSlot::Code).map(|s| s.as_ref()),
            Some("Fira Code")
        );
        // Back to the defaults removes the keys again.
        write_fonts(&path, &Fonts::default()).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value, serde_json::json!({"theme": "cute"}));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_interface_has_no_size_of_its_own_and_the_legacy_key_goes_away() {
        let dir = scratch("fonts-interface-size");
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"keep": 1, "interfaceFontSize": 20}"#).unwrap();
        let mut fonts = read_fonts(&path);
        assert_eq!(fonts.size(FontSlot::Interface), 16.);
        fonts.set_size(FontSlot::Interface, 20.);
        assert_eq!(fonts.size(FontSlot::Interface), 16.);
        assert_eq!(fonts, Fonts::default());
        write_fonts(&path, &fonts).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value, serde_json::json!({"keep": 1}));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_persisted_sizes_fall_back_to_the_defaults() {
        let dir = scratch("fonts-bad-size");
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{"interfaceFontSize": "big", "codeFontSize": -4, "terminalFontSize": 500}"#,
        )
        .unwrap();
        let fonts = read_fonts(&path);
        assert_eq!(fonts.size(FontSlot::Interface), 16.);
        assert_eq!(fonts.size(FontSlot::Code), 13.);
        assert_eq!(fonts.size(FontSlot::Terminal), 13.);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sizes_are_independent_and_only_the_family_is_inherited() {
        let mut fonts = Fonts::default();
        fonts.set_size(FontSlot::Code, 20.);
        assert_eq!(fonts.size(FontSlot::Interface), 16.);
        assert_eq!(fonts.size(FontSlot::Terminal), 13.);
        fonts.set(FontSlot::Code, Some("Fira Code".into()));
        assert_eq!(
            fonts.terminal_family(),
            Some(&SharedString::from("Fira Code"))
        );
        assert_eq!(fonts.size(FontSlot::Terminal), 13.);
        fonts.set(FontSlot::Terminal, Some("Menlo".into()));
        assert_eq!(fonts.terminal_family(), Some(&SharedString::from("Menlo")));
        // Clamping and NaN.
        fonts.set_size(FontSlot::Code, 400.);
        assert_eq!(fonts.size(FontSlot::Code), 32.);
        fonts.set_size(FontSlot::Code, f32::NAN);
        assert_eq!(fonts.size(FontSlot::Code), 13.);
        // Equal to the default is the same as unset (so drafts compare equal).
        fonts.set_size(FontSlot::Code, 13.);
        assert_eq!(fonts.code_size, Fonts::default().code_size);
    }

    #[test]
    fn fonts_persist_per_slot_and_default_removes_the_key() {
        let dir = scratch("fonts");
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"keep": 1, "interfaceScale": 1.25}"#).unwrap();
        for slot in FontSlot::ALL {
            assert_eq!(read_font(&path, slot), None);
        }
        let mut fonts = Fonts::default();
        fonts.set(
            FontSlot::Terminal,
            Some("  JetBrainsMono Nerd Font ".into()),
        );
        fonts.set(FontSlot::Code, Some("Fira Code".into()));
        write_fonts(&path, &fonts).unwrap();
        assert_eq!(
            read_font(&path, FontSlot::Terminal).as_deref(),
            Some("JetBrainsMono Nerd Font")
        );
        assert_eq!(
            read_font(&path, FontSlot::Code).as_deref(),
            Some("Fira Code")
        );
        assert_eq!(read_font(&path, FontSlot::Interface), None);
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["keep"], 1);
        assert_eq!(value["interfaceScale"], 1.25);
        assert_eq!(value["terminalFont"], "JetBrainsMono Nerd Font");
        fonts.set(FontSlot::Code, None);
        fonts.set(FontSlot::Terminal, Some("   ".into()));
        write_fonts(&path, &fonts).unwrap();
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(value.get("codeFont").is_none());
        assert!(value.get("terminalFont").is_none());
        assert_eq!(value["keep"], 1);
        std::fs::write(&path, r#"{"interfaceFont": 7, "codeFont": "  "}"#).unwrap();
        assert_eq!(read_font(&path, FontSlot::Interface), None);
        assert_eq!(read_font(&path, FontSlot::Code), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mix_blends_channels() {
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(0x102030, 0x102030, 0.7), 0x102030);
        assert_eq!(mix(0xff0000, 0x0000ff, 0.0), 0xff0000);
    }
}
