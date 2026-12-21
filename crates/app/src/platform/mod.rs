//! OS integration: the single-instance guard, the agents' command shims,
//! the user's `gsd` command, the Dock/window icons, the installed code
//! editors and web browsers, the window's display server on Linux, the power
//! state, whether a terminal's shell is idle and the system's trash.

pub mod browsers;
#[cfg(any(target_os = "linux", test))]
pub mod desktop_entry;
pub mod display;
pub mod font_metadata;
pub mod gsd;
pub mod icons;
pub mod ides;
pub mod instance;
pub mod power;
pub mod shell_idle;
pub mod shims;
pub mod trash;

/// Snapshot drive letters without probing each disk or network share.
#[cfg(windows)]
pub fn drive_letters() -> impl Iterator<Item = char> {
    // SAFETY: GetLogicalDrives takes no pointers; a failed call returns zero.
    let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter(move |letter| mask & (1 << (letter - b'A')) != 0)
        .map(char::from)
}
