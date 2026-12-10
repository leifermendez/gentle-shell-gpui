//! SVG rasterized off the main thread: the system-font database the scenes'
//! text needs, and one PNG of an SVG for the canvas and the generative UI's
//! chart export (`rasterize_at`).
//!
//! A frame's commands (`kit.js`) are written as SVG and rasterized with
//! resvg, one shape per command, the way [`super::paint_frame`] paints them.

use std::sync::{Arc, LazyLock};

use resvg::{tiny_skia, usvg};

/// The system fonts, loaded once: scenes draw glyphs in the app's monospace font.
static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = usvg::fontdb::Database::new();
    db.load_system_fonts();
    Arc::new(db)
});

#[cfg(not(target_os = "macos"))]
pub(crate) fn system_font_db() -> &'static usvg::fontdb::Database {
    &FONTS
}

/// `svg` drawn at `scale` into a `size` pixmap (also generative UI's chart
/// PNG export).
pub(crate) fn rasterize_at(
    svg: &str,
    size: (u32, u32),
    scale: f32,
) -> Result<tiny_skia::Pixmap, String> {
    let options = usvg::Options {
        fontdb: FONTS.clone(),
        font_family: crate::shared::ui::mono().to_string(),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(svg, &options).map_err(|e| e.to_string())?;
    let mut pixmap = tiny_skia::Pixmap::new(size.0, size.1).ok_or("no pixmap")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}
