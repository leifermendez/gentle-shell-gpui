//! Reading and writing `workspaces.json` under the user's data dir.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{SavedPane, SavedState};

fn file_path() -> Option<PathBuf> {
    crate::shared::data_dir::app().map(|dir| dir.join("workspaces.json"))
}

/// The saved list; empty when there is none or it can't be read. Folders a
/// build before #199 saved inside gentle-ai's managed install come back at
/// the profile, where a launch inside the install opens now
/// ([`super::heal_installed_roots`], `cli::default_cwd`).
pub fn load() -> SavedState {
    let mut state = file_path()
        .and_then(|path| load_from(&path))
        .unwrap_or_default();
    #[cfg(windows)]
    heal_pasted_root(&mut state);
    if let (Some(install), Some(home)) = (pi_rpc::managed_install_root(), dirs::home_dir()) {
        super::heal_installed_roots(&mut state, &install, &home, cfg!(windows));
    }
    state
}

/// Old switchers could save a pasted folder as the *name* of an empty
/// workspace at a drive root. Only recover the active, unambiguous case.
/// Never relocate tabs, probe UNC names or create a duplicate workspace.
#[cfg(windows)]
pub(super) fn heal_pasted_root(state: &mut SavedState) {
    use std::path::{Component, Prefix};

    let Some(space) = state.workspaces.get(state.current) else {
        return;
    };
    let disk_path = |path: &Path| {
        path.is_absolute()
            && matches!(path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
    };
    if !space.tabs.is_empty() || !disk_path(&space.root) || space.root.parent().is_some() {
        return;
    }
    let Some(path) =
        gentle_core::explorer::typed_path(&space.name, &gentle_core::backend::Backend::Local, true)
    else {
        return;
    };
    let path = PathBuf::from(path);
    if !disk_path(&path) || path.file_name().is_none() || !path.is_dir() {
        return;
    }
    let root = super::root_key(path);
    if super::find_root(state.workspaces.iter().map(|s| &s.root), &root).is_some() {
        return;
    }
    let name = super::unique_name(
        state.workspaces.iter().map(|s| s.name.as_str()),
        &crate::shared::ui::split_path(&root).1,
    );
    let space = &mut state.workspaces[state.current];
    space.root = root;
    space.name = name;
}

/// The saved list. Panes this build can't restore (a kind from a newer
/// build, say) are dropped, keeping every workspace and tab around them. A
/// file that still doesn't read is copied aside before the list starts
/// empty, since the next save replaces it.
pub(super) fn load_from(path: &Path) -> Option<SavedState> {
    let text = std::fs::read_to_string(path).ok()?;
    if let Ok(state) = serde_json::from_str(&text) {
        return Some(state);
    }
    let lenient = serde_json::from_str::<Value>(&text)
        .ok()
        .map(drop_unknown_panes)
        .and_then(|value| serde_json::from_value(value).ok());
    if lenient.is_none() {
        let _ = std::fs::copy(path, path.with_extension("json.unreadable"));
    }
    lenient
}

/// `state` without the panes that don't read as a [`SavedPane`]: a split
/// keeps its other side, a tab left without panes goes, and the focused
/// pane and active tab fall back to the first.
fn drop_unknown_panes(mut state: Value) -> Value {
    let Some(workspaces) = state.get_mut("workspaces").and_then(Value::as_array_mut) else {
        return state;
    };
    for workspace in workspaces {
        let Some(tabs) = workspace.get_mut("tabs").and_then(Value::as_array_mut) else {
            continue;
        };
        let before = tabs.len();
        tabs.retain_mut(
            |tab| match tab.get_mut("layout").map(Value::take).and_then(prune) {
                Some((layout, changed)) => {
                    tab["layout"] = layout;
                    if changed {
                        tab["focused"] = 0.into();
                    }
                    true
                }
                None => false,
            },
        );
        if tabs.len() != before {
            workspace["active_tab"] = 0.into();
        }
    }
    state
}

/// A layout without its unreadable leaves, and whether any went; `None`
/// when none is left.
fn prune(node: Value) -> Option<(Value, bool)> {
    if let Some(leaf) = node.get("leaf") {
        return serde_json::from_value::<SavedPane>(leaf.clone())
            .is_ok()
            .then_some((node, false));
    }
    let split = node.get("split")?;
    let first = split.get("first").cloned().and_then(prune);
    let second = split.get("second").cloned().and_then(prune);
    match (first, second) {
        (Some((first, a)), Some((second, b))) => {
            let mut node = node;
            node["split"]["first"] = first;
            node["split"]["second"] = second;
            Some((node, a || b))
        }
        (Some((only, _)), None) | (None, Some((only, _))) => Some((only, true)),
        (None, None) => None,
    }
}

pub fn save(state: &SavedState) -> std::io::Result<()> {
    match file_path() {
        Some(path) => save_to(&path, state),
        None => Ok(()),
    }
}

/// Written to a sibling and renamed over, so a crash mid-write keeps the old list.
pub(super) fn save_to(path: &Path, state: &SavedState) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(state).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(&tmp, path)
}
