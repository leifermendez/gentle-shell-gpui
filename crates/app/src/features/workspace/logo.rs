//! A workspace's uploaded logo: the file itself (SVG or PNG), kept in the
//! app's `badges/` folder, and the bytes GPUI draws.
//!
//! A logo is checked once, when it is uploaded: 1 MB at most, square, and at
//! least 64×64, so a badge never draws a stretched or blurry mark. The
//! workspace only saves the file's name; the file lives here, so moving or
//! deleting the one the person picked changes nothing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, Image, ImageFormat};

use crate::shared::data_dir;

/// The largest logo accepted, in bytes.
pub const MAX_BYTES: usize = 1024 * 1024;
/// The smallest side accepted, in pixels.
pub const MIN_SIDE: u32 = 64;

/// Why a picked file is not a logo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Larger than [`MAX_BYTES`].
    TooLarge,
    /// Not an SVG and not a PNG.
    Format,
    /// Unreadable, or no size to check.
    Unreadable,
    /// Not as tall as it is wide.
    NotSquare,
    /// A side under [`MIN_SIDE`].
    TooSmall,
}

impl Refused {
    /// The picker's line for it.
    pub fn text(self, cx: &App) -> String {
        let key = match self {
            Self::TooLarge => "workspace.badge.logo.too_large",
            Self::Format => "workspace.badge.logo.format",
            Self::Unreadable => "workspace.badge.logo.unreadable",
            Self::NotSquare => "workspace.badge.logo.not_square",
            Self::TooSmall => "workspace.badge.logo.too_small",
        };
        crate::shared::language::text(cx, key)
    }
}

/// The folder the logos live in.
pub fn dir() -> Option<PathBuf> {
    data_dir::app().map(|dir| dir.join("badges"))
}

/// The file of the logo named `name`, when the folder is known.
pub fn path(name: &str) -> Option<PathBuf> {
    dir().map(|dir| dir.join(name))
}

/// The format of `bytes`, from its first bytes: SVG is text, PNG has a
/// signature of its own.
fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some(ImageFormat::Png);
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let head = head.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    // A comment or the XML declaration may come first; the root element is
    // the first `<svg` either way.
    head.starts_with("<svg").then_some(ImageFormat::Svg)
}

/// The side of a square SVG, from its `width`/`height` or, when those are
/// relative, its `viewBox`.
fn svg_side(bytes: &[u8]) -> Option<u32> {
    let text = String::from_utf8_lossy(bytes);
    let root = &text[text.find("<svg")?..];
    let root = &root[..root.find('>').unwrap_or(root.len())];
    let attribute = |name: &str| -> Option<String> {
        let at = root.find(&format!("{name}="))?;
        let rest = &root[at + name.len() + 1..];
        let quote = rest.chars().next()?;
        let rest = &rest[quote.len_utf8()..];
        Some(rest[..rest.find(quote)?].trim().to_string())
    };
    // A pixel length; `%` and friends say nothing about the drawing itself.
    let pixels = |value: String| -> Option<f32> {
        let number = value.trim_end_matches("px").parse::<f32>().ok()?;
        (number.is_finite() && number > 0.).then_some(number)
    };
    if let (Some(width), Some(height)) = (attribute("width"), attribute("height"))
        && let (Some(width), Some(height)) = (pixels(width), pixels(height))
    {
        return Some(width.max(height).round() as u32);
    }
    let view_box: Vec<f32> = attribute("viewBox")?
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|part| part.parse::<f32>().ok())
        .collect();
    let side = view_box.get(2..4)?.iter().cloned().fold(0.0_f32, f32::max);
    (side > 0.).then(|| side.round() as u32)
}

/// Whether `bytes` can be a logo, or why not.
pub fn check(bytes: &[u8]) -> Result<ImageFormat, Refused> {
    if bytes.len() > MAX_BYTES {
        return Err(Refused::TooLarge);
    }
    let format = format_of(bytes).ok_or(Refused::Format)?;
    let (width, height) = match format {
        ImageFormat::Svg => {
            let side = svg_side(bytes).ok_or(Refused::Unreadable)?;
            (side, side)
        }
        _ => {
            let size = imagesize::blob_size(bytes).map_err(|_| Refused::Unreadable)?;
            (size.width as u32, size.height as u32)
        }
    };
    if width != height {
        return Err(Refused::NotSquare);
    }
    if width < MIN_SIDE {
        return Err(Refused::TooSmall);
    }
    Ok(format)
}

/// Stores `bytes` as `name` in [`dir`], replacing a file of that name.
pub fn store(name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let dir = dir().ok_or_else(|| std::io::Error::other("the app has no data folder"))?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(name), bytes)
}

/// The name for a new logo: the picked file's stem, kept readable, plus a
/// short hash of its bytes so two workspaces never share a file by accident.
pub fn name_for(picked: &std::path::Path, bytes: &[u8]) -> String {
    let stem: String = picked
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    let stem = stem.trim_matches('-');
    let extension = if format_of(bytes) == Some(ImageFormat::Svg) {
        "svg"
    } else {
        "png"
    };
    let hash = hash(bytes);
    if stem.is_empty() {
        format!("logo-{hash:016x}.{extension}")
    } else {
        format!("{stem}-{hash:016x}.{extension}")
    }
}

/// The hash that keeps two logos apart (the first 8 bytes of a stable one).
fn hash(bytes: &[u8]) -> u64 {
    // FNV-1a: tiny, stable across runs, and enough to keep names apart.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

thread_local! {
    /// What was read and decoded already: a badge draws on every frame, and
    /// reading the file each time would be work per frame for no change.
    static CACHED: std::cell::RefCell<HashMap<String, Option<Arc<Image>>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// The image to draw for the logo named `name`, read once and kept.
///
/// `None` when there is no such file (a workspace moved from another
/// computer) or it can't be read: the badge then falls back to its initials.
pub fn image(name: &str) -> Option<Arc<Image>> {
    let cached = CACHED.with(|cache| cache.borrow().get(name).cloned());
    if let Some(hit) = cached {
        return hit;
    }
    let read = path(name)
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| {
            let format = format_of(&bytes)?;
            Some(Arc::new(Image::from_bytes(format, bytes)))
        });
    CACHED.with(|cache| {
        cache.borrow_mut().insert(name.to_string(), read.clone());
    });
    read
}

/// Drops what was read for `name`, so the next draw reads the file again.
pub fn forget(name: &str) {
    CACHED.with(|cache| {
        cache.borrow_mut().remove(name);
    });
}

/// What the picker says about a stored logo: its weight in bytes and its
/// side in pixels.
pub fn details(name: &str) -> Option<(u64, u32)> {
    let path = path(name)?;
    let bytes = std::fs::metadata(&path).ok()?.len();
    let content = std::fs::read(&path).ok()?;
    let side = match format_of(&content)? {
        ImageFormat::Svg => svg_side(&content)?,
        _ => {
            let size = imagesize::blob_size(&content).ok()?;
            size.width as u32
        }
    };
    Some((bytes, side))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The smallest valid PNG: 64×64, one color.
    fn png(side: u32) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        let image = image::RgbaImage::from_pixel(side, side, image::Rgba([200, 40, 90, 255]));
        image
            .write_to(&mut buffer, image::ImageFormat::Png)
            .expect("png");
        buffer.into_inner()
    }

    fn svg(side: u32) -> Vec<u8> {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{side}" height="{side}" viewBox="0 0 {side} {side}"><rect width="{side}" height="{side}" fill="#db2777"/></svg>"##
        )
        .into_bytes()
    }

    #[test]
    fn a_square_png_or_svg_is_a_logo() {
        assert_eq!(check(&png(64)), Ok(ImageFormat::Png));
        assert_eq!(check(&png(512)), Ok(ImageFormat::Png));
        assert_eq!(check(&svg(64)), Ok(ImageFormat::Svg));
    }

    #[test]
    fn a_file_that_is_not_square_or_is_too_small_is_refused() {
        assert_eq!(check(&png(32)), Err(Refused::TooSmall));
        assert_eq!(check(&svg(32)), Err(Refused::TooSmall));
        let mut buffer = std::io::Cursor::new(Vec::new());
        let wide = image::RgbaImage::from_pixel(128, 64, image::Rgba([1, 2, 3, 255]));
        wide.write_to(&mut buffer, image::ImageFormat::Png).unwrap();
        assert_eq!(check(&buffer.into_inner()), Err(Refused::NotSquare));
    }

    #[test]
    fn text_and_oversized_files_are_refused() {
        assert_eq!(check(b"not an image"), Err(Refused::Format));
        assert_eq!(check(&vec![0x89; MAX_BYTES + 1]), Err(Refused::TooLarge));
    }

    #[test]
    fn a_name_keeps_the_picked_stem_and_never_collides() {
        let name = name_for(std::path::Path::new("/tmp/My Logo!.PNG"), &png(64));
        assert!(name.starts_with("My-Logo"), "{name}");
        assert!(name.ends_with(".png"), "{name}");
        let other = name_for(std::path::Path::new("/tmp/My Logo!.PNG"), &png(128));
        assert_ne!(name, other, "different bytes, different file");
        let svg_name = name_for(std::path::Path::new("/tmp/x.svg"), &svg(64));
        assert!(svg_name.ends_with(".svg"), "{svg_name}");
        assert!(name_for(std::path::Path::new("/"), &png(64)).starts_with("logo-"));
    }
}
