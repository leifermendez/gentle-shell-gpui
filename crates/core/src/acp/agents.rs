//! LAYER: Domain
//! BigO: O(n log n) score:2
//! keywords: [ExternalAgent, InstallCandidates, OwnProgram, NewestBuild, SignedIn]
//! GOAL: Describe the external ACP agents the app runs: how to start, sign in and find them, without IO.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// An agent the app runs over ACP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExternalAgent {
    /// Stable id (`cursor`), for settings and tabs.
    pub id: &'static str,
    /// The visible name.
    pub name: &'static str,
    /// The program, as found on the PATH.
    pub program: &'static str,
    /// Arguments that start it as an ACP server.
    pub acp_args: &'static [&'static str],
    /// Arguments that sign in (run in a terminal: it opens a browser).
    pub login_args: &'static [&'static str],
    /// Arguments that print its sign-in state as JSON.
    pub status_args: &'static [&'static str],
    /// What to say when it is not installed.
    pub install_hint: &'static str,
}

const CURSOR: ExternalAgent = ExternalAgent {
    id: "cursor",
    name: "Cursor",
    program: "cursor-agent",
    acp_args: &["acp"],
    login_args: &["login"],
    status_args: &["status", "--format", "json"],
    install_hint: "curl https://cursor.com/install -fsS | bash",
};

/// Cursor Agent (`cursor-agent acp`).
pub fn cursor() -> ExternalAgent {
    CURSOR
}

/// Every external agent, in the order the app lists them.
pub fn all() -> [ExternalAgent; 1] {
    [CURSOR]
}

pub fn by_id(id: &str) -> Option<ExternalAgent> {
    all().into_iter().find(|agent| agent.id == id)
}

impl ExternalAgent {
    /// Where to look when it is not on the PATH, in order: its own
    /// installer's `~/.local/bin`, then the folder Zed downloads its builds
    /// to (one `v_<date>_<hash>` folder per build, see [`newest_build`],
    /// each with `dist-package/<program>`).
    pub fn install_candidates(&self, home: &Path, os: &str) -> Vec<PathBuf> {
        let zed = match os {
            "macos" => home.join("Library/Application Support/Zed"),
            "windows" => home.join("AppData/Local/Zed"),
            _ => home.join(".local/share/zed"),
        };
        vec![
            home.join(".local/bin").join(self.program),
            zed.join("external_agents/registry").join(self.id),
        ]
    }

    /// Whether `resolved`, a program found under this agent's name with its
    /// links followed, is the agent's own: every build of it keeps the name,
    /// while another tool that installs itself as `cursor-agent` is a link to
    /// a program called something else.
    pub fn is_own_program(&self, resolved: &Path) -> bool {
        resolved
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case(self.program))
    }

    /// The sign-in command typed in a terminal for `program`: quoted for a
    /// POSIX shell, or for PowerShell (`windows`), when the path needs it.
    pub fn login_command(&self, program: &str, windows: bool) -> String {
        let args = self.login_args.join(" ");
        if windows {
            return format!("& '{}' {args}", program.replace('\'', "''"));
        }
        let plain = program
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c));
        if plain {
            format!("{program} {args}")
        } else {
            format!("'{}' {args}", program.replace('\'', r"'\''"))
        }
    }
}

/// The newest of Zed's build folders (`v_2026.12.10_<hash>`): their names
/// sort by date. Other entries are ignored.
pub fn newest_build(names: &mut [String]) -> Option<&str> {
    names.sort();
    names
        .iter()
        .rev()
        .find(|name| name.starts_with("v_"))
        .map(String::as_str)
}

/// Whether the status JSON says it is signed in; `None` for anything else
/// (an older build that prints text), so the app tries the session instead.
pub fn signed_in(status_json: &str) -> Option<bool> {
    let json: Value = serde_json::from_str(status_json.trim()).ok()?;
    json["isAuthenticated"].as_bool()
}
