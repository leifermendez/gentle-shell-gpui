//! The Issues pane's pure helpers: which remote is the repository's main
//! one, the colors a label's GitHub hex becomes, the wall-clock time of an
//! RFC 3339 stamp, and the search; plus the heartbeat settings and the
//! per-cwd tab registry.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gentle_core::git::issue_heartbeat::Settings as HeartbeatSettings;
use gentle_core::git::issues::{FACTORY_RUN_MARKER, Issue};
use gpui_kit::{App, BorrowAppContext as _, Global, Hsla, rgb};

use crate::shared::pane::PaneId;
use crate::shared::themes;

// --- tab registry ------------------------------------------------------------

/// Per-repository registry of agent tabs opened from GitHub issues.
/// Keyed by repository toplevel path; inner map: pane id → issue number.
#[derive(Default)]
pub struct IssueTabRegistry(HashMap<PathBuf, HashMap<PaneId, u64>>);

impl Global for IssueTabRegistry {}

impl IssueTabRegistry {
    /// Record that pane `id` in `toplevel` is working on `issue`.
    pub fn register(toplevel: PathBuf, id: PaneId, issue: u64, cx: &mut App) {
        cx.update_default_global::<Self, _>(|r, _| {
            r.0.entry(toplevel).or_default().insert(id, issue);
        });
    }

    /// Remove pane `id` from every registered cwd (called on pane close).
    pub fn deregister(id: PaneId, cx: &mut App) {
        cx.update_default_global::<Self, _>(|r, _| {
            for inner in r.0.values_mut() {
                inner.remove(&id);
            }
            r.0.retain(|_, m| !m.is_empty());
        });
    }

    /// Issue numbers for all panes currently open in `toplevel`.
    pub fn tabs_for(toplevel: &Path, cx: &App) -> Vec<u64> {
        cx.try_global::<Self>()
            .and_then(|r| r.0.get(toplevel))
            .map(|m| m.values().copied().collect())
            .unwrap_or_default()
    }
}

// --- persisted heartbeat settings --------------------------------------------

const HEARTBEAT_KEY: &str = "issuesHeartbeat";

/// Read the persisted heartbeat settings (defaults + clamp applied).
/// The enabled flag is intentionally NOT persisted (opt-in is per-view).
pub fn read_heartbeat_settings() -> HeartbeatSettings {
    let Some(path) = themes::store_path() else {
        return HeartbeatSettings::default();
    };
    themes::read_key(&path, HEARTBEAT_KEY)
        .and_then(|v| serde_json::from_value::<HeartbeatSettings>(v).ok())
        .unwrap_or_default()
        .validated()
}

/// Persist the heartbeat settings (clamp applied before writing).
pub fn write_heartbeat_settings(settings: &HeartbeatSettings) -> std::io::Result<()> {
    let path = themes::store_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no data dir"))?;
    let v = serde_json::to_value(settings.clone().validated()).map_err(std::io::Error::other)?;
    themes::write_key(&path, HEARTBEAT_KEY, v)
}

/// The main remote's URL from `git remote -v`: `origin`'s, else the first
/// remote's fetch URL.
pub fn main_remote(remote_v: &str) -> Option<String> {
    let fetches: Vec<(&str, &str)> = remote_v
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            let url = fields.next()?;
            (fields.next() == Some("(fetch)")).then_some((name, url))
        })
        .collect();
    fetches
        .iter()
        .find(|(name, _)| *name == "origin")
        .or(fetches.first())
        .map(|(_, url)| (*url).to_string())
}

/// A label's GitHub color (`rrggbb`, `#` optional) as a color.
pub fn label_bg(hex: &str) -> Option<Hsla> {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(rgb(value).into())
}

/// A label's text color: its own hue, made to read on the app's surface
/// (lifted on a dark theme, deepened on a light one).
pub fn label_ink(hex: &str, light: bool) -> Hsla {
    let Some(mut color) = label_bg(hex) else {
        return gpui_kit::hsla(0., 0., 0.7, 1.);
    };
    color.l = if light {
        color.l.min(0.42)
    } else {
        color.l.max(0.62)
    };
    color
}

/// The Unix milliseconds of an RFC 3339 stamp as GitHub writes it
/// (`2026-12-09T10:36:11Z`, `…+02:00`, with or without a fraction).
pub fn rfc3339_ms(text: &str) -> Option<i64> {
    let (date, rest) = text.trim().split_once(['T', 't', ' '])?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: i64 = date.next()?.parse().ok()?;
    let day: i64 = date.next()?.parse().ok()?;
    if date.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (time, offset) = match rest.find(['Z', 'z', '+', '-']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "Z"),
    };
    let mut time = time.split(':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let second = time.next()?.split('.').next()?;
    let second: i64 = second.parse().ok()?;
    if time.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let offset_secs = match offset {
        "Z" | "z" => 0,
        rest if rest.starts_with(['+', '-']) => {
            let (hours, minutes) = rest[1..].split_once(':').unwrap_or((&rest[1..], "0"));
            let hours: i64 = hours.parse().ok()?;
            let minutes: i64 = minutes.parse().ok()?;
            let secs = hours * 3600 + minutes * 60;
            if rest.starts_with('-') { -secs } else { secs }
        }
        _ => return None,
    };
    let days = days_from_civil(year, month, day);
    Some((days * 86_400 + hour * 3600 + minute * 60 + second - offset_secs) * 1000)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Hinnant's
/// `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Issue number from an [`agent_prompt`] string.  Recognises the factory
/// command (`bbc factory run --issue <n> …`, strict numeric token) and the
/// legacy format (`Work on GitHub issue #<n>: …`).
pub fn issue_from_prompt(prompt: &str) -> Option<u64> {
    if let Some(rest) = prompt.strip_prefix(FACTORY_RUN_MARKER) {
        let token = rest.split(' ').next()?;
        return if !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit()) {
            token.parse().ok()
        } else {
            None
        };
    }
    let rest = prompt.split_once("GitHub issue #")?.1;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Whether `issue` matches `query`: its number, its title or a label's name.
/// A `#n` query names an issue (its number, exactly); everything matches an
/// empty query.
pub fn matches(issue: &Issue, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    if let Some(digits) = query.strip_prefix('#') {
        return digits.parse::<u64>() == Ok(issue.number);
    }
    issue.title.to_lowercase().contains(&query)
        || issue.number.to_string() == query
        || issue
            .labels
            .iter()
            .any(|label| label.name.to_lowercase().contains(&query))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gentle_core::git::issues::{Label, State};

    #[test]
    fn the_main_remote_is_origin_else_the_first_one() {
        let both = "origin\thttps://github.com/o/r.git (fetch)\n\
                    origin\thttps://github.com/o/r.git (push)\n\
                    upstream\tgit@github.com:x/y.git (fetch)\n\
                    upstream\tgit@github.com:x/y.git (push)\n";
        assert_eq!(
            main_remote(both).as_deref(),
            Some("https://github.com/o/r.git")
        );
        let upstream_only = "upstream\tgit@github.com:x/y.git (fetch)\n";
        assert_eq!(
            main_remote(upstream_only).as_deref(),
            Some("git@github.com:x/y.git")
        );
        assert_eq!(main_remote(""), None);
    }

    #[test]
    fn labels_take_their_github_color_and_a_readable_ink() {
        let red = label_bg("d73a4a").unwrap();
        assert!(red.l < 0.6, "{red:?}");
        // A dark label lifts on the dark theme and stays readable on light.
        assert!(label_ink("0e8a16", false).l >= 0.62);
        assert!(label_ink("ffffff", true).l <= 0.42);
        // The hue is the label's own, not the surface's.
        let ink = label_ink("d73a4a", false);
        assert!((ink.h - red.h).abs() < 0.01, "{ink:?}");
        assert!(label_bg("nope").is_none());
        assert!(label_bg("d73a4").is_none());
        assert_eq!(label_bg("#d73a4a"), label_bg("d73a4a"));
    }

    #[test]
    fn the_stamp_reads_as_unix_milliseconds() {
        assert_eq!(rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_ms("2026-12-09T10:36:11Z"), Some(1_796_812_571_000));
        assert_eq!(
            rfc3339_ms("2026-12-09T12:36:11+02:00"),
            Some(1_796_812_571_000)
        );
        assert_eq!(
            rfc3339_ms("2026-12-09T10:36:11.500Z"),
            Some(1_796_812_571_000)
        );
        assert_eq!(rfc3339_ms("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        assert_eq!(rfc3339_ms("not a date"), None);
        assert_eq!(rfc3339_ms("2026-13-09T10:36:11Z"), None);
        assert_eq!(rfc3339_ms(""), None);
    }

    fn issue() -> Issue {
        Issue {
            number: 172,
            title: "Cooldown race".into(),
            state: State::Open,
            labels: vec![Label {
                name: "bug".into(),
                color: "d73a4a".into(),
            }],
            assignees: Vec::new(),
            author: None,
            created_at: "2026-12-09T10:36:11Z".into(),
            updated_at: "2026-12-09T11:00:00Z".into(),
            url: "https://github.com/o/r/issues/172".into(),
            pull_requests: Vec::new(),
            body: None,
        }
    }

    #[test]
    fn the_search_keeps_numbers_titles_and_labels() {
        let issue = issue();
        assert!(matches(&issue, ""));
        assert!(matches(&issue, "172"));
        assert!(matches(&issue, "#172"));
        assert!(matches(&issue, "cooldown"));
        assert!(matches(&issue, "BUG"));
        assert!(!matches(&issue, "173"));
        assert!(!matches(&issue, "login"));
        // A number in a title is a title match, not just the issue's own.
        assert!(!matches(&issue, "#9"));
    }

    #[test]
    fn an_agent_prompt_names_the_issue_it_was_opened_from() {
        let prompt = gentle_core::git::issues::agent_prompt(&issue());
        assert_eq!(issue_from_prompt(&prompt), Some(172));

        assert_eq!(
            issue_from_prompt("bbc factory run --issue 172 --progress"),
            Some(172)
        );
        // Partial token → None.
        assert_eq!(
            issue_from_prompt("bbc factory run --issue 172abc --progress"),
            None
        );
        assert_eq!(
            issue_from_prompt("bbc factory run --issue --progress"),
            None
        );

        // Legacy format still recognised.
        assert_eq!(
            issue_from_prompt(
                "Work on GitHub issue #172: Fix login\nhttps://github.com/o/r/issues/172"
            ),
            Some(172)
        );

        assert_eq!(issue_from_prompt("Work on #172"), None);
        assert_eq!(issue_from_prompt("Fix the build"), None);
        assert_eq!(issue_from_prompt(""), None);
    }

    #[test]
    fn heartbeat_settings_roundtrip_through_temp_file() {
        use gentle_core::git::issue_heartbeat::{
            DEFAULT_INTERVAL_SECS, DEFAULT_MAX_THREADS, Settings as HS,
        };
        let dir = std::env::temp_dir().join(format!(
            "gs-issues-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        // Write via themes helpers.
        let want = HS {
            max_threads: 3,
            interval_secs: 90,
        };
        let v = serde_json::to_value(want.clone()).unwrap();
        themes::write_key(&path, HEARTBEAT_KEY, v).unwrap();

        // Read back.
        let got: HS = themes::read_key(&path, HEARTBEAT_KEY)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap();
        assert_eq!(got.max_threads, want.max_threads);
        assert_eq!(got.interval_secs, want.interval_secs);

        // Missing file returns defaults without panicking.
        let missing = dir.join("missing.json");
        let default_got: HS = themes::read_key(&missing, HEARTBEAT_KEY)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        assert_eq!(default_got.max_threads, DEFAULT_MAX_THREADS);
        assert_eq!(default_got.interval_secs, DEFAULT_INTERVAL_SECS);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
