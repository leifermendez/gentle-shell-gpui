//! LAYER: Interface
//! BigO: O(1) score:5
//! keywords: [BitMascot, InstallExtension]
//! GOAL: Expose Bit's per-tab view and install its bundled extension.
//! Bit, the summary mascot over an agent tab's conversation
//! (`odd/tasks/bit-summary-mascot.md`). Every agent loads the bundled
//! `gentle-bit.ts` extension ([`install_extension`]), which publishes Bit's
//! state on the `gentle-bit.state` widget; the tab hands each record to its
//! [`BitMascot`] (`session/events.rs`), which draws the avatar, the bubble and
//! the settings panel over the conversation and answers with the hidden
//! `/gentle-bit:event` command. The pure rules live in `gentle_core::bit`.

use std::path::PathBuf;

mod state;
mod view;

pub use state::BitMascot;

const SOURCE: &str = include_str!("gentle-bit.ts");

/// Writes the extension to the app's data folder; its path, or `None` when
/// it can't be written.
pub fn install_extension() -> Option<PathBuf> {
    let path = crate::shared::data_dir::app()?
        .join("extensions")
        .join("gentle-bit.ts");
    crate::features::genui::write_if_changed(&path, SOURCE)?;
    Some(path)
}
