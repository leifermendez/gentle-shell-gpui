//! The two embedded BBC palettes and the user's appearance settings.
//! UI and terminal colors switch together without a filesystem watcher.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use gentle_core::{fonts, interface_size};
use gpui_kit::{App, Global, SharedString};
use serde_json::Value;

use crate::shared::{backdrop, ui};

/// The theme used when nothing else is chosen (and the fallback for unknown names).
pub const DEFAULT_THEME: &str = "BBC Shell";

/// One theme, as opaque `0xRRGGBB` colors. UI roles are resolved from it by
/// `ui::Palette::new`; the terminal reads `ansi`, `fg`, `bg`, `cursor`.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: String,
    pub light: bool,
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
}

/// Linear blend of two `0xRRGGBB` colors: `t = 0` is `a`, `t = 1` is `b`.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let x = ((a >> shift) & 0xff) as f32;
        let y = ((b >> shift) & 0xff) as f32;
        ((x + (y - x) * t).round().clamp(0., 255.) as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// The brand files are compiled into the executable, never resolved from
/// agent homes or a user-writable theme directory.
fn embedded(text: &str, light: bool) -> Theme {
    let value: Value = serde_json::from_str(text).expect("valid BBC palette");
    let name = value["name"].as_str().expect("BBC palette name");
    let color = |key: &str| {
        let hex = value["vars"][key]
            .as_str()
            .and_then(|s| s.strip_prefix('#'))
            .unwrap_or_else(|| panic!("{name}: missing {key}"));
        u32::from_str_radix(hex, 16).expect("BBC palette RGB")
    };
    Theme {
        name: name.into(),
        light,
        bg: color("bg"),
        fg: color("text"),
        muted: color("muted"),
        faint: color("dim"),
        accent: color("accent"),
        accent_active: color("accentActive"),
        raised: color("userMessageBg"),
        border: color("border"),
        heading: color("heading"),
        info: color("steel"),
        success: color("success"),
        danger: color("error"),
        warning: color("warning"),
        cursor: color("accentActive"),
        selection: color("selection"),
        ansi: if light {
            [
                0x1f2937, 0xdc2626, 0x15803d, 0xb45309, 0x2563eb, 0xdb2777, 0x0e7490, 0x4b5563,
                0x6b7280, 0xef4444, 0x16a34a, 0xd97706, 0x3b82f6, 0xbe185d, 0x0891b2, 0x111827,
            ]
        } else {
            [
                0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xdb2777, 0x39c5cf, 0xb1bac4,
                0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xf778ba, 0x56d4dd, 0xffffff,
            ]
        },
    }
}

pub fn load_catalog() -> [Theme; 2] {
    [
        embedded(include_str!("../../themes/BBC-Shell.json"), false),
        embedded(include_str!("../../themes/BBC-Shell-Light.json"), true),
    ]
}

/// An obsolete saved theme falls back without rewriting the user's file.
fn pick_default(catalog: &[Theme], persisted: Option<&str>) -> usize {
    let name = persisted.unwrap_or(DEFAULT_THEME).trim();
    catalog
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(name))
        .unwrap_or(0)
}

thread_local! {
    static STARTUP_SETTINGS: RefCell<Option<(PathBuf, Rc<Value>)>> = const { RefCell::new(None) };
}

/// Share one read across synchronous UI initializers only. A missing or
/// malformed file gives all of them the same defaults, including on first run.
pub(crate) fn with_startup_settings(path: Option<PathBuf>, init: impl FnOnce()) {
    let Some(path) = path else { return init() };
    let settings = read_settings(&path).unwrap_or_default();
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            STARTUP_SETTINGS.set(None);
        }
    }
    STARTUP_SETTINGS.set(Some((path, settings)));
    let _clear = Clear;
    init();
}

/// `<app data dir>/settings.json` (`shared::data_dir`).
pub fn store_path() -> Option<PathBuf> {
    STARTUP_SETTINGS
        .with_borrow(|saved| saved.as_ref().map(|(path, _)| path.clone()))
        .or_else(|| super::data_dir::app().map(|dir| dir.join("settings.json")))
}

fn read_settings(path: &Path) -> Option<Rc<Value>> {
    let cached = STARTUP_SETTINGS.with_borrow(|saved| {
        saved
            .as_ref()
            .filter(|(file, _)| file == path)
            .map(|(_, value)| Rc::clone(value))
    });
    cached.or_else(|| {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok().map(Rc::new)
    })
}

/// The persisted interface size in percent (`interfaceScale` holds the
/// factor, `1.25` for 125 %), rounded and kept in range.
fn read_interface_size(settings: &Value) -> Option<u16> {
    interface_size::from_factor(settings.get("interfaceScale")?.as_f64()?)
}

/// `key` of the app's settings file, if the file and the key exist.
pub(crate) fn read_key(path: &Path, key: &str) -> Option<Value> {
    read_settings(path)?.get(key).cloned()
}

/// The settings file's keys, to change some and write it back: none when the
/// file doesn't exist yet, an error when it exists but can't be read or isn't
/// a JSON object, so a save never replaces settings it couldn't read.
fn settings_to_update(path: &Path) -> std::io::Result<serde_json::Map<String, Value>> {
    // Never merge a change into the startup snapshot, even during init.
    STARTUP_SETTINGS.with_borrow_mut(|saved| {
        if saved.as_ref().is_some_and(|(file, _)| file == path) {
            *saved = None;
        }
    });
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
    let mut object = settings_to_update(path)?;
    object.insert(key.to_string(), new);
    write_settings(path, object)
}

/// Set `theme` in the app's settings file, keeping every other key.
pub fn write_persisted(path: &Path, name: &str) -> std::io::Result<()> {
    write_key(path, "theme", Value::String(name.to_string()))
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
fn read_font(settings: &Value, slot: FontSlot) -> Option<String> {
    fonts::normalize(settings.get(slot.key())?.as_str()?)
}

/// The persisted families and sizes (families not yet checked against the
/// installed ones); invalid values are the defaults.
fn read_fonts(settings: &Value) -> Fonts {
    let mut fonts = Fonts::default();
    for slot in FontSlot::ALL {
        fonts.set(slot, read_font(settings, slot).map(SharedString::from));
        if !slot.has_size() {
            continue;
        }
        let size = settings
            .get(slot.size_key())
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
}

impl Resolved {
    fn new(theme: &Theme) -> Self {
        Self {
            palette: ui::Palette::new(theme),
            term: TermColors::new(theme),
        }
    }
}

static CATALOG: LazyLock<[Theme; 2]> = LazyLock::new(load_catalog);
// Both palettes are immutable. A paint only needs the index, not a lock
// or a fresh contrast calculation. Zero is dark until startup reads the mode.
static RESOLVED: LazyLock<[Resolved; 2]> =
    LazyLock::new(|| std::array::from_fn(|i| Resolved::new(&CATALOG[i])));
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Read the active UI palette.
pub fn palette<R>(read: impl FnOnce(&ui::Palette) -> R) -> R {
    read(&RESOLVED[ACTIVE.load(Ordering::Relaxed)].palette)
}

/// Read the active terminal colors.
pub fn term<R>(read: impl FnOnce(&TermColors) -> R) -> R {
    read(&RESOLVED[ACTIVE.load(Ordering::Relaxed)].term)
}

pub fn window_background() -> gpui_kit::WindowBackgroundAppearance {
    gpui_kit::WindowBackgroundAppearance::Opaque
}

pub struct Themes {
    pub catalog: &'static [Theme; 2],
    pub active: usize,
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

/// Apply the saved BBC mode and the independent size and font preferences.
pub fn init(cx: &mut App) {
    let settings = store_path()
        .as_deref()
        .and_then(read_settings)
        .unwrap_or_default();
    let persisted = settings.get("theme").and_then(Value::as_str);
    let interface_size = read_interface_size(&settings).unwrap_or(interface_size::DEFAULT);
    let mut chosen = read_fonts(&settings);
    let mut names = None;
    for slot in FontSlot::ALL {
        if let Some(stored) = chosen.get(slot).cloned() {
            let names = names.get_or_insert_with(|| cx.text_system().all_font_names());
            let found =
                fonts::installed(&stored, names).map(|name| SharedString::from(name.to_string()));
            chosen.set(slot, found);
        }
    }

    let catalog = &*CATALOG;
    let active = pick_default(catalog, persisted);
    ACTIVE.store(active, Ordering::Relaxed);
    cx.set_global(Themes {
        catalog,
        active,
        interface_size,
        fonts: chosen,
    });
    ui::apply_theme(cx);
    backdrop::init(cx);
}

/// Apply the catalog theme at `index` everywhere and persist the choice.
pub fn select(index: usize, cx: &mut App) {
    let themes = cx.global_mut::<Themes>();
    if index == themes.active {
        return;
    }
    let Some(theme) = themes.catalog.get(index) else {
        return;
    };
    themes.active = index;
    ACTIVE.store(index, Ordering::Relaxed);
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
        let catalog = load_catalog();
        let [dark, light] = &catalog;
        assert_eq!(dark.name, "BBC Shell");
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
        assert_eq!(dark.ansi[4], 0x58a6ff);
        assert_eq!(light.name, "BBC Shell Light");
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
        assert_eq!(light.ansi[4], 0x2563eb);
    }

    #[test]
    fn only_bbc_modes_are_restored() {
        let catalog = load_catalog();
        for name in [None, Some("Nord"), Some("removed"), Some("BBC Shell")] {
            assert!(!catalog[pick_default(&catalog, name)].light);
        }
        assert!(catalog[pick_default(&catalog, Some(" bbc shell LIGHT "))].light);
    }

    #[test]
    fn startup_reads_share_one_file_only_until_initialization_ends() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("settings.json");
        let other = dir.0.join("other.json");
        std::fs::write(&path, r#"{"theme":"dark","interfaceScale":1.25}"#).unwrap();
        std::fs::write(&other, r#"{"theme":"other"}"#).unwrap();
        with_startup_settings(Some(path.clone()), || {
            assert_eq!(store_path().as_ref(), Some(&path));
            assert_eq!(
                read_interface_size(&read_settings(&path).unwrap()),
                Some(125)
            );
            std::fs::write(&path, r#"{"theme":"light"}"#).unwrap();
            assert_eq!(read_key(&path, "theme"), Some(Value::from("dark")));
            assert_eq!(read_key(&other, "theme"), Some(Value::from("other")));
        });
        assert_eq!(read_key(&path, "theme"), Some(Value::from("light")));
    }

    #[test]
    fn startup_defaults_never_replace_newer_settings_on_save() {
        let dir = crate::TestDir::new();
        let path = dir.0.join("settings.json");
        with_startup_settings(Some(path.clone()), || {
            std::fs::write(&path, r#"{"keep":42}"#).unwrap();
            assert_eq!(read_key(&path, "keep"), None);
            write_persisted(&path, DEFAULT_THEME).unwrap();
            assert_eq!(read_key(&path, "keep"), Some(Value::from(42)));
            assert_eq!(read_key(&path, "theme"), Some(Value::from(DEFAULT_THEME)));
        });
        assert_eq!(read_key(&path, "keep"), Some(Value::from(42)));
    }

    #[test]
    fn persisting_keeps_other_keys() {
        let dir = scratch("persist");
        let path = dir.join("nested").join("settings.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"keep": 1, "theme": "Nord", "transparency": 0.25}"#,
        )
        .unwrap();
        write_persisted(&path, "BBC Shell Light").unwrap();
        assert_eq!(
            read_key(&path, "theme"),
            Some(Value::from("BBC Shell Light"))
        );
        assert_eq!(read_key(&path, "keep"), Some(Value::from(1)));
        assert_eq!(read_key(&path, "transparency"), Some(Value::from(0.25)));
        // The interface size shares it too, stored as a factor.
        assert_eq!(read_interface_size(&read_settings(&path).unwrap()), None);
        write_interface_size(&path, 125).unwrap();
        assert_eq!(
            read_interface_size(&read_settings(&path).unwrap()),
            Some(125)
        );
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["interfaceScale"], 1.25);
        std::fs::write(&path, r#"{"interfaceScale": "big"}"#).unwrap();
        assert_eq!(read_interface_size(&read_settings(&path).unwrap()), None);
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

        assert!(write_persisted(&path, DEFAULT_THEME).is_err());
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
        let back = read_fonts(&read_settings(&path).unwrap());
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
        let mut fonts = read_fonts(&read_settings(&path).unwrap());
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
        let fonts = read_fonts(&read_settings(&path).unwrap());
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
        let initial = read_settings(&path).unwrap();
        for slot in FontSlot::ALL {
            assert_eq!(read_font(&initial, slot), None);
        }
        let mut fonts = Fonts::default();
        fonts.set(
            FontSlot::Terminal,
            Some("  JetBrainsMono Nerd Font ".into()),
        );
        fonts.set(FontSlot::Code, Some("Fira Code".into()));
        write_fonts(&path, &fonts).unwrap();
        let value = read_settings(&path).unwrap();
        assert_eq!(
            read_font(&value, FontSlot::Terminal).as_deref(),
            Some("JetBrainsMono Nerd Font")
        );
        assert_eq!(
            read_font(&value, FontSlot::Code).as_deref(),
            Some("Fira Code")
        );
        assert_eq!(read_font(&value, FontSlot::Interface), None);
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
        let settings = read_settings(&path).unwrap();
        assert_eq!(read_font(&settings, FontSlot::Interface), None);
        assert_eq!(read_font(&settings, FontSlot::Code), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mix_blends_channels() {
        assert_eq!(mix(0x000000, 0xffffff, 0.5), 0x808080);
        assert_eq!(mix(0x102030, 0x102030, 0.7), 0x102030);
        assert_eq!(mix(0xff0000, 0x0000ff, 0.0), 0xff0000);
    }
}
