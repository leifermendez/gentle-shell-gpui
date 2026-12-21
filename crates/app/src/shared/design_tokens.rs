//! `docs/design-tokens.svg`, built from both BBC Shell palettes through
//! `ui::Palette::new` and laid out by `gentle_core::design_board`. The test
//! fails while the committed board differs from what the code resolves today.

use gentle_core::design_board::{self, Board, Swatch, ThemeTokens, Tokens};
use gpui_kit::Hsla;

use crate::shared::themes::{self, Theme};
use crate::shared::ui::Palette;

const REGENERATE: &str =
    "UPDATE_DESIGN_TOKENS=1 cargo test -p gentle-shell-gpui --bin gentle-shell-gpui design_tokens";

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design-tokens.svg");

fn swatch(c: Hsla) -> Swatch {
    let c = gpui_kit::Rgba::from(c);
    Swatch::from_unit(c.r, c.g, c.b, c.a)
}

/// `theme`'s tokens, each read from the `Palette` field its `ui` function
/// returns.
fn theme_tokens(theme: &Theme) -> ThemeTokens {
    let p = Palette::new(theme);
    ThemeTokens {
        name: theme.name.clone(),
        light: p.light,
        backdrop: theme.bg,
        window: swatch(p.window_bg),
        tokens: Tokens {
            fg: swatch(p.fg),
            muted: swatch(p.muted),
            faint: swatch(p.faint),
            accent: swatch(p.accent),
            on_accent: swatch(p.on_accent),
            petal: swatch(p.accent),
            petal_active: swatch(p.accent_active),
            champagne: swatch(p.champagne),
            info: swatch(p.info),
            success: swatch(p.success),
            danger: swatch(p.danger),
            warning: swatch(p.warning),
            purple: swatch(p.purple),
            teal: swatch(p.teal),
            panel: swatch(p.panel),
            surface: swatch(p.surface),
            surface_hover: swatch(p.surface_hover),
            raised: swatch(p.raised),
            well: swatch(p.well),
            screen_bg: swatch(p.screen),
            popover_bg: swatch(p.popover),
            backdrop: swatch(p.backdrop),
            border: swatch(p.border),
            border_strong: swatch(p.border_strong),
            input: swatch(p.input),
        },
    }
}

/// The board for both BBC Shell themes, in catalog order.
fn board_svg() -> String {
    design_board::svg(&Board {
        regenerate: REGENERATE.to_string(),
        themes: themes::load_catalog().iter().map(theme_tokens).collect(),
    })
}

mod tests {
    use super::*;

    #[test]
    fn board_is_current() {
        let fresh = board_svg();
        if std::env::var_os("UPDATE_DESIGN_TOKENS").is_some() {
            std::fs::write(PATH, &fresh).expect("write docs/design-tokens.svg");
            return;
        }
        // A Windows checkout may turn the file's line endings into CRLF.
        let committed = std::fs::read_to_string(PATH)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            committed == fresh,
            "docs/design-tokens.svg is stale (the palette or the board changed). Regenerate it with:\n  {REGENERATE}"
        );
    }
}
