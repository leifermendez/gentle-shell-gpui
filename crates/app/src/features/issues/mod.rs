//! The Issues pane: a GitHub repository's issues, read with the GitHub CLI
//! in the workspace folder, with the ones already being worked on marked.
//!
//! The folder is looked for a repository whose main remote is on GitHub
//! (`git remote -v`, `gentle_core::git::avatar::github_repo`); then `gh` says
//! whether the repository has issues and lists them. Local branches are read
//! so an issue a branch names shows as in progress
//! (`gentle_core::git::issues::progress`), and clicking one opens an agent tab
//! that works on it. Every `gh` call runs off the UI thread.
//!
//! When opt-in AI suggestions are enabled, a background heartbeat fetches
//! issues with their body excerpts and asks the configured Gentle Shell model
//! which ones are ready to start. Suggestions appear in a panel above the
//! list; clicking one opens a new independent agent tab.

pub(crate) mod model;

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::Stdio;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gentle_core::git::avatar::github_repo;
use gentle_core::git::issue_heartbeat::{
    self, MAX_INTERVAL_SECS, MAX_MAX_THREADS, MIN_INTERVAL_SECS, MIN_MAX_THREADS, Recommendation,
    Settings as HeartbeatSettings, build_snapshot, cap_prompt_utf16, validate_response,
};
use gentle_core::git::issues::{
    self, Filter, GhError, Issue, Label, Progress, State as IssueState, agent_prompt, enabled_args,
    list_args_paginated, list_args_with_body, parse_enabled, parse_issues,
};
use gentle_core::sessions::relative_time;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::backend::Folder;
use crate::features::git::{self, gh};
use crate::features::issues::model::{
    IssueTabRegistry, read_heartbeat_settings, write_heartbeat_settings,
};
use crate::shared::button::ActionButton;
use crate::shared::language;
use crate::shared::pane::AskAgent;
use crate::shared::themes;
use crate::shared::ui;

/// The pane's row height (px at 100%).
const ROW_HEIGHT: f32 = 46.;
/// Labels a row shows before the rest are counted.
const ROW_LABELS: usize = 3;
/// How long one AI analysis may run before being abandoned.
const ANALYSIS_TIMEOUT: Duration = Duration::from_secs(90);

// ---------------------------------------------------------------------------
// Stage

/// What the pane has to show.
enum Stage {
    /// Looking for the repository and asking `gh`.
    Reading,
    /// The folder is not a git repository.
    NotARepository,
    /// No remote of the repository is on GitHub; the main one's URL, if any.
    NotOnGitHub(Option<String>),
    /// The repository turned its issues off.
    Disabled,
    /// The issues `filter` selects.
    Listed(Vec<Issue>),
    /// `gh` could not read them.
    Failed(GhError),
}

// ---------------------------------------------------------------------------
// AI suggest state

/// The current state of the opt-in AI suggestion panel.
enum SuggestState {
    /// Feature is disabled; panel is hidden.
    Off,
    /// Feature is enabled; waiting for the first heartbeat cycle.
    Pending,
    /// Analysis is in progress.
    Loading,
    /// Analysis completed; zero or more recommendations ready.
    Ready(Vec<Recommendation>),
    /// No open agent slots (max_threads all taken).
    NoCapacity,
    /// Analysis failed; holds a locale key to look up for display.
    Error(&'static str),
}

// ---------------------------------------------------------------------------
// Analysis pipeline types (all off-UI-thread)

struct AnalysisInput {
    toplevel: PathBuf,
    prompt: String,
    candidate_numbers: Vec<u64>,
    available: usize,
    cache_key: u64,
}

enum AnalysisResult {
    Ready {
        cache_key: u64,
        recs: Vec<Recommendation>,
    },
    Error {
        cache_key: u64,
        message: &'static str,
    },
}

// ---------------------------------------------------------------------------
// Read pipeline

/// One read of the pane, all of it off the UI thread.
struct Read {
    toplevel: PathBuf,
    /// `(owner, repository)`, when the main remote is on GitHub.
    github: Option<(String, String)>,
    branches: Vec<String>,
    stage: Stage,
}

/// The pane's read: the repository, its local branches, then `gh`.
/// `gh_limit` controls how many issues to fetch; `with_body` requests the
/// body field (needed for AI excerpt analysis).
fn read(cwd: PathBuf, filter: Filter, gh_limit: u32, with_body: bool) -> Read {
    let Some(repo) = git::toplevel(&Folder::here(cwd.clone())) else {
        return Read {
            toplevel: cwd,
            github: None,
            branches: Vec::new(),
            stage: Stage::NotARepository,
        };
    };
    let toplevel = repo.path().to_path_buf();
    let remote_v = git::run(&repo, &["remote", "-v"]).unwrap_or_default();
    let remote = model::main_remote(&remote_v);
    let Some(github) = remote.as_deref().and_then(github_repo) else {
        return Read {
            toplevel,
            github: None,
            branches: Vec::new(),
            stage: Stage::NotOnGitHub(remote),
        };
    };
    let branches = git::refs_snapshot(&repo)
        .map(|refs| refs.branches.into_iter().map(|entry| entry.name).collect())
        .unwrap_or_default();
    let repo_name = format!("{}/{}", github.0, github.1);
    let mut enabled = enabled_args();
    enabled.insert(2, repo_name.clone());
    let stage = match gh::run(&toplevel, &gh::args(&enabled)) {
        Ok(answer) if parse_enabled(&answer) == Some(false) => Stage::Disabled,
        Err(error) => Stage::Failed(error),
        Ok(_) => match list_issues(&repo_name, filter, gh_limit, with_body, |args| {
            gh::run(&toplevel, args)
        }) {
            Ok(issues) => Stage::Listed(issues),
            Err(error) => Stage::Failed(error),
        },
    };
    Read {
        toplevel,
        github: Some(github),
        branches,
        stage,
    }
}

/// If `gh issue list` succeeds without a JSON list, ask the repository API
/// directly. Never retry authentication or rate-limit errors via another path.
fn list_issues(
    repo: &str,
    filter: Filter,
    limit: u32,
    with_body: bool,
    mut run: impl FnMut(&[&str]) -> Result<String, GhError>,
) -> Result<Vec<Issue>, GhError> {
    let mut args = if with_body {
        list_args_with_body(filter, limit)
    } else {
        list_args_paginated(filter, limit)
    };
    args.extend(["--repo".to_string(), repo.to_string()]);
    let output = run(&gh::args(&args))?;
    if let Ok(issues) = parse_issues(&output) {
        return Ok(issues);
    }

    let state = if filter == Filter::Closed {
        "closed"
    } else {
        "open"
    };
    let assignee = if filter == Filter::Mine {
        let login = run(&["api", "user", "--jq", ".login"])?;
        format!("&assignee={}", login.trim())
    } else {
        String::new()
    };
    let mut issues = Vec::new();
    // REST returns PRs in the same stream. Page by the original length, not
    // the number of issues left after filtering those PRs out.
    for page in 1.. {
        let endpoint =
            format!("repos/{repo}/issues?state={state}&per_page=100&page={page}{assignee}");
        let payload = run(&["api", &endpoint])?;
        let mut rows: Vec<serde_json::Map<String, serde_json::Value>> =
            serde_json::from_str(&payload).map_err(|e| GhError::Other(e.to_string()))?;
        let last = rows.len() < 100;
        rows.retain(|row| row.get("pull_request").is_none());
        for row in &mut rows {
            for (from, to) in [
                ("user", "author"),
                ("html_url", "url"),
                ("created_at", "createdAt"),
                ("updated_at", "updatedAt"),
            ] {
                if let Some(value) = row.remove(from) {
                    row.insert(to.into(), value);
                }
            }
            if !with_body {
                row.remove("body");
            }
        }
        issues.extend(parse_issues(&serde_json::json!(rows).to_string()).map_err(GhError::Other)?);
        if last || issues.len() >= limit as usize {
            issues.truncate(limit as usize);
            return Ok(issues);
        }
    }
    unreachable!()
}

fn can_launch(number: u64, tabs: &[u64], max: u8) -> bool {
    tabs.len() < usize::from(max) && !tabs.contains(&number)
}

/// Run one AI analysis off the UI thread. Returns when complete or on timeout.
fn run_analysis(input: AnalysisInput) -> AnalysisResult {
    let spec = match crate::features::backend::shell_spec(&input.toplevel) {
        Ok(s) => s,
        Err(_) => {
            return AnalysisResult::Error {
                cache_key: input.cache_key,
                message: "issues.suggest.error.launch",
            };
        }
    };
    let mut command = spec.print_command([
        "--print",
        "--no-session",
        "--no-tools",
        "--no-extensions",
        "--thinking",
        "off",
    ]);
    command.stderr(Stdio::null());
    // Send the prompt via stdin, not argv: Windows .cmd launchers mangle
    // quotes and newlines in arguments, and cmd.exe caps the command line at
    // 8 191 characters — both would silently truncate or corrupt the prompt.
    let error_key = |key: &'static str| AnalysisResult::Error {
        cache_key: input.cache_key,
        message: key,
    };
    match pi_rpc::output_within_stdin(&mut command, input.prompt.into_bytes(), ANALYSIS_TIMEOUT) {
        Err(pi_rpc::LaunchError::Spawn | pi_rpc::LaunchError::Pipe) => {
            error_key("issues.suggest.error.launch")
        }
        Err(pi_rpc::LaunchError::Timeout) => error_key("issues.suggest.error.timeout"),
        Ok((false, _)) => error_key("issues.suggest.error.model"),
        Ok((true, output)) => {
            match validate_response(&output, &input.candidate_numbers, input.available) {
                Ok(recs) => AnalysisResult::Ready {
                    cache_key: input.cache_key,
                    recs,
                },
                Err(_) => error_key("issues.suggest.error.invalid"),
            }
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// The filter control's label, and the empty state it earns.
fn filter_key(filter: Filter) -> &'static str {
    match filter {
        Filter::Open => "issues.filter.open",
        Filter::Closed => "issues.filter.closed",
        Filter::Mine => "issues.filter.mine",
    }
}

fn filter_empty_key(filter: Filter) -> &'static str {
    match filter {
        Filter::Open => "issues.empty.open",
        Filter::Closed => "issues.empty.closed",
        Filter::Mine => "issues.empty.mine",
    }
}

/// The filter the control cycles to next.
fn next_filter(filter: Filter) -> Filter {
    match filter {
        Filter::Open => Filter::Closed,
        Filter::Closed => Filter::Mine,
        Filter::Mine => Filter::Open,
    }
}

/// Hash of the final capped prompt + repository toplevel + locale + candidate
/// numbers after cap. Detects when the AI input has changed between cycles.
fn snapshot_key(prompt: &str, toplevel: &std::path::Path, locale: &str, candidates: &[u64]) -> u64 {
    let mut h = DefaultHasher::new();
    prompt.hash(&mut h);
    toplevel.hash(&mut h);
    locale.hash(&mut h);
    candidates.hash(&mut h);
    h.finish()
}

// ---------------------------------------------------------------------------
// IssuesView

pub struct IssuesView {
    /// The folder the pane was opened in.
    cwd: PathBuf,
    /// The repository's top level, or `cwd` outside one.
    toplevel: PathBuf,
    github: Option<(String, String)>,
    stage: Stage,
    branches: Vec<String>,
    /// Issue numbers for which open agent tabs exist (from the tab registry).
    tab_issues: Vec<u64>,
    filter: Filter,
    /// Narrows the loaded issues by number, title or label.
    query: String,
    /// The loaded issues the search keeps, with their progress.
    rows: Rc<Vec<(Issue, Progress)>>,
    search: Entity<InputState>,
    /// Wall clock of the last read, Unix ms, for relative ages.
    now_ms: i64,
    loading: bool,
    /// Total issues fetched from gh before the search filter is applied.
    loaded_total: usize,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    _read: Task<()>,
    _subscriptions: Vec<Subscription>,

    // --- pagination ----------------------------------------------------------
    /// Current gh `--limit` (starts at issues::LIMIT, +100 on "load more").
    gh_limit: u32,

    // --- AI suggestions ------------------------------------------------------
    /// Whether the AI suggestion panel is enabled (non-persisted: always starts
    /// off so consent is per-view instance, never silently applied cross-repo).
    suggest_enabled: bool,
    /// Persisted heartbeat settings (interval, max_threads).
    suggest_settings: HeartbeatSettings,
    /// Current suggestion state.
    suggest_state: SuggestState,
    /// Hash of the last analyzed snapshot; used to skip unchanged inputs.
    suggest_cache_key: u64,
    /// Open issues with body fetched independently by the heartbeat each tick.
    /// Separate from the browsing `stage` and its filter.
    heartbeat_issues: Vec<Issue>,
    /// Background heartbeat task (dropped to stop it).
    _heartbeat: Task<()>,
}

impl Focusable for IssuesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl IssuesView {
    pub fn new(cwd: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder(language::text(cx, "issues.search")));
        let subscriptions = vec![cx.subscribe(&search, |this, input, event, cx| {
            if let InputEvent::Change = event {
                this.query = input.read(cx).value().to_string();
                this.relayout();
                cx.notify();
            }
        })];
        // Suggest is always off at view creation — user must opt in explicitly.
        // This prevents the feature from silently activating across repos.
        let suggest_settings = read_heartbeat_settings();
        let mut this = Self {
            toplevel: cwd.clone(),
            cwd,
            github: None,
            stage: Stage::Reading,
            branches: Vec::new(),
            tab_issues: Vec::new(),
            filter: Filter::Open,
            query: String::new(),
            rows: Rc::new(Vec::new()),
            search,
            now_ms: 0,
            loading: false,
            loaded_total: 0,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            _read: Task::ready(()),
            _subscriptions: subscriptions,
            gh_limit: issues::LIMIT,
            suggest_enabled: false,
            suggest_settings,
            suggest_state: SuggestState::Off,
            suggest_cache_key: 0,
            heartbeat_issues: Vec::new(),
            _heartbeat: Task::ready(()),
        };
        this.refresh(&[], cx);
        this
    }

    // -----------------------------------------------------------------------
    // Refresh

    /// Read the issues again. The `tab_issues` parameter is ignored; the live
    /// `IssueTabRegistry` is used instead so counts are always accurate.
    pub fn refresh(&mut self, _tab_issues: &[u64], cx: &mut Context<Self>) {
        self.loading = true;
        let cwd = self.cwd.clone();
        let filter = self.filter;
        let gh_limit = self.gh_limit;
        // Body fetching is handled independently by the heartbeat; browsing
        // never requests it so the payload stays small.
        self._read = cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { read(cwd, filter, gh_limit, false) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.toplevel = read.toplevel;
                this.github = read.github;
                this.branches = read.branches;
                this.loaded_total = match &read.stage {
                    Stage::Listed(issues) => issues.len(),
                    _ => 0,
                };
                this.stage = read.stage;
                this.now_ms = now_ms();
                // Refresh tab_issues from the live registry.
                this.tab_issues = IssueTabRegistry::tabs_for(&this.toplevel, cx);
                this.relayout();
                cx.notify();
            });
        });
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Heartbeat

    /// (Re)start the background heartbeat task. Each tick independently re-reads
    /// open issues with body, then runs analysis — entirely separate from the
    /// user's browsing filter and from the browsing `stage`. The old task is
    /// dropped, cancelling any in-flight sleep (but not an in-progress analysis,
    /// which runs detached and is ignored on return).
    fn start_heartbeat(&mut self, cx: &mut Context<Self>) {
        self._heartbeat = cx.spawn(async move |view, cx| {
            let mut first = true;
            loop {
                // Gather parameters; break if the view is gone or suggest disabled.
                let params = match view.update(cx, |this, _| {
                    if !this.suggest_enabled {
                        return None;
                    }
                    Some((
                        this.cwd.clone(),
                        this.gh_limit,
                        this.suggest_settings.clone(),
                    ))
                }) {
                    Ok(Some(p)) => p,
                    Ok(None) | Err(_) => break,
                };
                let (cwd, gh_limit, settings) = params;

                // Sleep between ticks; fire immediately on the very first.
                if !first {
                    cx.background_executor()
                        .timer(Duration::from_secs(settings.interval_secs as u64))
                        .await;
                }
                first = false;

                // Fresh read of open issues with body, independent of the
                // browsing filter and the current `stage`.
                let fresh_read = cx
                    .background_executor()
                    .spawn(async move { read(cwd, Filter::Open, gh_limit, true) })
                    .await;

                let input = match view.update(cx, move |this, cx| {
                    if fresh_read.github != this.github || fresh_read.toplevel != this.toplevel {
                        this.suggest_enabled = false;
                        this.heartbeat_issues.clear();
                        this.suggest_state = SuggestState::Off;
                        cx.notify();
                        return None;
                    }
                    let Stage::Listed(issues) = fresh_read.stage else {
                        this.heartbeat_issues.clear();
                        this.suggest_state = SuggestState::Error("issues.suggest.error.read");
                        cx.notify();
                        return None;
                    };
                    this.branches = fresh_read.branches;
                    this.heartbeat_issues = issues;
                    this.tab_issues = IssueTabRegistry::tabs_for(&this.toplevel, cx);
                    this.relayout();
                    cx.notify();
                    this.prepare_analysis(cx)
                }) {
                    Ok(Some(input)) => input,
                    Ok(None) => continue,
                    Err(_) => break, // view dropped
                };

                // Run the AI analysis off the UI thread.
                let result = cx
                    .background_executor()
                    .spawn(async move { run_analysis(input) })
                    .await;

                // Apply the result back on the UI thread.
                if view
                    .update(cx, |this, cx| this.apply_suggest_result(result, cx))
                    .is_err()
                {
                    break; // view dropped
                }
            }
        });
    }

    /// Build an `AnalysisInput` from `self.heartbeat_issues` (freshly fetched
    /// open issues with body). Returns `None` when analysis should be skipped:
    /// disabled, no data yet, no candidates, or snapshot unchanged (unless the
    /// previous state was an error or NoCapacity → Ready transition).
    fn prepare_analysis(&mut self, cx: &mut Context<Self>) -> Option<AnalysisInput> {
        if !self.suggest_enabled {
            return None;
        }

        let issues = &self.heartbeat_issues;
        let toplevel = self.toplevel.clone();
        let settings = self.suggest_settings.clone();
        let locale = language::code(cx);

        let tab_issues = IssueTabRegistry::tabs_for(&toplevel, cx);
        let available = issue_heartbeat::available_threads(settings.max_threads, tab_issues.len());

        if available == 0 {
            if !matches!(self.suggest_state, SuggestState::NoCapacity) {
                self.suggest_state = SuggestState::NoCapacity;
                cx.notify();
            }
            return None;
        }

        let body_excerpts: HashMap<u64, String> = issues
            .iter()
            .filter_map(|i| {
                i.body.as_ref().map(|b| {
                    (
                        i.number,
                        b.chars()
                            .take(issue_heartbeat::BODY_EXCERPT_CHARS)
                            .collect(),
                    )
                })
            })
            .collect();

        let mut snapshot = build_snapshot(
            issues,
            &self.branches,
            &tab_issues,
            &body_excerpts,
            settings.max_threads,
        );

        snapshot.available = available;
        let prompt = cap_prompt_utf16(&mut snapshot, &locale, 24_000);
        let cand_nums: Vec<u64> = snapshot.candidates.iter().map(|c| c.number).collect();

        // No candidates: flip to Ready([]) without a model call.
        if cand_nums.is_empty() {
            self.suggest_cache_key = 0;
            self.suggest_state = SuggestState::Ready(Vec::new());
            cx.notify();
            return None;
        }

        // Cache key: hash of final capped prompt + toplevel + locale + candidates
        // (after cap). This catches prompt changes from new bodies or locale switches.
        let key = snapshot_key(&prompt, &toplevel, &locale, &cand_nums);

        // Skip when unchanged — but allow retry after error or NoCapacity→Ready.
        let was_blocked = matches!(
            self.suggest_state,
            SuggestState::Error(_) | SuggestState::NoCapacity
        );
        if key == self.suggest_cache_key
            && !was_blocked
            && matches!(self.suggest_state, SuggestState::Ready(_))
        {
            return None;
        }

        self.suggest_state = SuggestState::Loading;
        self.suggest_cache_key = key;
        cx.notify();

        Some(AnalysisInput {
            toplevel,
            prompt,
            candidate_numbers: cand_nums,
            available: snapshot.available,
            cache_key: key,
        })
    }

    /// Apply an analysis result, dropping it if stale (the snapshot changed
    /// while the analysis was running) or if suggest was disabled.
    fn apply_suggest_result(&mut self, result: AnalysisResult, cx: &mut Context<Self>) {
        if !self.suggest_enabled {
            return;
        }
        match result {
            AnalysisResult::Ready { cache_key, recs } => {
                if cache_key != self.suggest_cache_key {
                    return; // stale
                }
                self.suggest_state = SuggestState::Ready(recs);
            }
            AnalysisResult::Error { cache_key, message } => {
                if cache_key != self.suggest_cache_key {
                    return; // stale
                }
                self.suggest_state = SuggestState::Error(message);
            }
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Actions

    /// Toggle the AI suggestion panel on or off.  The enabled state is
    /// intentionally not persisted so the user opts in per repository session.
    fn toggle_suggest(&mut self, cx: &mut Context<Self>) {
        self.suggest_enabled = !self.suggest_enabled;
        if self.suggest_enabled {
            self.suggest_state = SuggestState::Pending;
            self.suggest_cache_key = 0;
            self.heartbeat_issues.clear();
            self.start_heartbeat(cx);
        } else {
            self.suggest_state = SuggestState::Off;
            self.heartbeat_issues.clear();
            self._heartbeat = Task::ready(());
        }
        cx.notify();
    }

    /// Increase the page limit by 100 and re-read.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        self.gh_limit = self.gh_limit.saturating_add(100);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh(&[], cx);
    }

    /// Update and persist the heartbeat interval.
    fn set_interval(&mut self, secs: u16, cx: &mut Context<Self>) {
        let clamped = secs.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS);
        if self.suggest_settings.interval_secs == clamped {
            return;
        }
        self.suggest_settings.interval_secs = clamped;
        let _ = write_heartbeat_settings(&self.suggest_settings);
        if self.suggest_enabled {
            self.start_heartbeat(cx); // restart with new interval
        }
        cx.notify();
    }

    /// Update and persist the max-threads setting.
    fn set_max_threads(&mut self, n: u8, cx: &mut Context<Self>) {
        let clamped = n.clamp(MIN_MAX_THREADS, MAX_MAX_THREADS);
        if self.suggest_settings.max_threads == clamped {
            return;
        }
        self.suggest_settings.max_threads = clamped;
        let _ = write_heartbeat_settings(&self.suggest_settings);
        if self.suggest_enabled {
            self.suggest_state = SuggestState::Pending;
            self.suggest_cache_key = 0;
        }
        cx.notify();
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh(&[], cx);
    }

    /// The tab and pane label: `Issues · <owner/repository>`.
    pub fn title(&self) -> SharedString {
        title_for(self.github.as_ref(), &self.cwd).into()
    }

    // -----------------------------------------------------------------------
    // Layout

    /// Rebuild the rows from the loaded issues and the search.
    fn relayout(&mut self) {
        let Stage::Listed(loaded) = &self.stage else {
            self.rows = Rc::new(Vec::new());
            return;
        };
        let branches = &self.branches;
        let tabs = &self.tab_issues;
        self.rows = Rc::new(
            loaded
                .iter()
                .filter(|issue| model::matches(issue, &self.query))
                .map(|issue| (issue.clone(), issues::progress(issue, branches, tabs)))
                .collect(),
        );
    }

    // -----------------------------------------------------------------------
    // Actions on issues

    /// Open an agent tab in the repository that works on `issue`.
    fn work_on(&self, issue: &Issue, window: &mut Window, cx: &mut App) {
        window.dispatch_action(
            Box::new(AskAgent {
                cwd: self.toplevel.clone(),
                prompt: agent_prompt(issue),
            }),
            cx,
        );
    }

    /// What says `progress` is being worked on, in a few words: the branches
    /// that name the issue, the pull requests closing it, an agent tab
    /// opened from it. `None` when nothing does.
    fn progress_reason(&self, progress: &Progress, cx: &App) -> Option<String> {
        if !progress.is_active() {
            return None;
        }
        let mut parts: Vec<String> = progress.branches.clone();
        let pull_request = language::text(cx, "issues.tab.pull_request");
        for number in &progress.pull_requests {
            parts.push(format!("{pull_request}{number}"));
        }
        if progress.agent_tab {
            parts.push(language::text(cx, "issues.progress.tab"));
        }
        Some(format!(
            "{} {}",
            language::text(cx, "issues.progress.prefix"),
            parts.join(" · ")
        ))
    }

    // -----------------------------------------------------------------------
    // Rendering: header

    fn render_header(&mut self, cx: &mut Context<Self>) -> Div {
        let filter = self.filter;
        let filter_button = ActionButton::new("issues-filter")
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Funnel))
            .label(language::text(cx, filter_key(filter)))
            .disabled(self.loading)
            .tooltip(language::text(cx, "issues.filter.tip"))
            .on_click(cx.listener(|this, _, _, cx| {
                let next = next_filter(this.filter);
                this.set_filter(next, cx);
            }));
        let search = ui::field()
            .flex_1()
            .min_w(rems(90. / 16.))
            .max_w(rems(240. / 16.))
            .h(rems(26. / 16.))
            .px_2()
            .gap_1p5()
            .child(Icon::new(IconName::Search).xsmall().text_color(ui::faint()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.search).appearance(false).xsmall()),
            );

        let suggest_enabled = self.suggest_enabled;
        let suggest_btn = ActionButton::new("suggest-toggle")
            .ghost()
            .xsmall()
            .icon(Icon::new(IconName::Sparkles))
            .label(language::text(cx, "issues.suggest.toggle"))
            .disabled(self.github.is_none() && !suggest_enabled)
            .tooltip(if suggest_enabled {
                language::text(cx, "issues.suggest.disable")
            } else {
                language::text(cx, "issues.suggest.consent")
            })
            .when(suggest_enabled, |b| b.selected(true))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_suggest(cx)));

        h_flex()
            .flex_none()
            .flex_wrap()
            .py_1()
            .px_4()
            .gap_2()
            .child(
                Icon::new(IconName::CircleDot)
                    .small()
                    .text_color(ui::muted()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(rems(13. / 16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::fg())
                    .child(language::text(cx, "workspace.pane_kind.issues")),
            )
            .when_some(self.github.clone(), |d, (owner, repo)| {
                d.child(
                    ui::chip(format!("{owner}/{repo}"), ui::muted())
                        .min_w_0()
                        .truncate(),
                )
            })
            .child(div().flex_1().min_w_0())
            .child(filter_button)
            .child(search)
            .when(self.loading, |d| {
                d.child(Spinner::new().xsmall().color(ui::muted()))
            })
            .child(
                ActionButton::new("issues-refresh")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::RefreshCw))
                    .tooltip(language::text(cx, "issues.refresh"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.refresh(&[], cx);
                    })),
            )
            .child(suggest_btn)
    }

    // -----------------------------------------------------------------------
    // Rendering: AI suggest panel

    fn render_suggest_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let interval = self.suggest_settings.interval_secs;
        let max_tabs = self.suggest_settings.max_threads;

        // Settings row: interval +/- and max tabs +/-.
        let can_dec_interval = interval > MIN_INTERVAL_SECS;
        let can_inc_interval = interval < MAX_INTERVAL_SECS;
        let can_dec_max = max_tabs > MIN_MAX_THREADS;
        let can_inc_max = max_tabs < MAX_MAX_THREADS;

        let settings_row = h_flex()
            .flex_wrap()
            .gap_3()
            .items_center()
            // Interval control
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(language::text(cx, "issues.suggest.settings.interval")),
                    )
                    .child(
                        ActionButton::new("suggest-interval-dec")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Minus))
                            .disabled(!can_dec_interval)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_interval(interval.saturating_sub(15), cx);
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(ui::mono())
                            .text_color(ui::fg())
                            .child(format!(
                                "{}{}",
                                interval,
                                language::text(cx, "issues.suggest.settings.interval.unit")
                            )),
                    )
                    .child(
                        ActionButton::new("suggest-interval-inc")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
                            .disabled(!can_inc_interval)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_interval(interval.saturating_add(15), cx);
                            })),
                    ),
            )
            // Max tabs control
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(language::text(cx, "issues.suggest.settings.max")),
                    )
                    .child(
                        ActionButton::new("suggest-max-dec")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Minus))
                            .disabled(!can_dec_max)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_max_threads(max_tabs.saturating_sub(1), cx);
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(ui::mono())
                            .text_color(ui::fg())
                            .child(max_tabs.to_string()),
                    )
                    .child(
                        ActionButton::new("suggest-max-inc")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
                            .disabled(!can_inc_max)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_max_threads(max_tabs.saturating_add(1), cx);
                            })),
                    ),
            );

        // Panel header row.
        let panel_header = h_flex()
            .flex_none()
            .flex_wrap()
            .py_1()
            .px_4()
            .gap_2()
            .items_center()
            .child(
                Icon::new(IconName::Sparkles)
                    .xsmall()
                    .text_color(ui::accent()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(rems(12. / 16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::fg())
                    .child(language::text(cx, "issues.suggest.toggle")),
            )
            .child(div().flex_1().min_w_0())
            .child(settings_row)
            .child(
                ActionButton::new("suggest-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "issues.suggest.disable"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_suggest(cx))),
            );

        // Panel body.
        let body: AnyElement = match &self.suggest_state {
            SuggestState::Off | SuggestState::Pending => h_flex()
                .px_4()
                .py_2()
                .gap_2()
                .items_center()
                .child(Spinner::new().xsmall().color(ui::muted()))
                .child(
                    div()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(language::text(cx, "issues.suggest.empty")),
                )
                .into_any_element(),

            SuggestState::Loading => h_flex()
                .px_4()
                .py_2()
                .gap_2()
                .items_center()
                .child(Spinner::new().xsmall().color(ui::accent()))
                .child(
                    div()
                        .text_xs()
                        .text_color(ui::muted())
                        .child(language::text(cx, "issues.suggest.loading")),
                )
                .into_any_element(),

            SuggestState::Ready(recs) if recs.is_empty() => div()
                .px_4()
                .py_2()
                .text_xs()
                .text_color(ui::muted())
                .child(language::text(cx, "issues.suggest.empty"))
                .into_any_element(),

            SuggestState::Ready(recs) => {
                // Pre-collect into AnyElement (which is 'static) to avoid
                // the borrow-escapes-FnMut-closure error from cx.
                let recs = recs.clone();
                let rows: Vec<AnyElement> = recs
                    .iter()
                    .enumerate()
                    .map(|(ix, rec)| self.render_suggest_row(rec, ix, cx))
                    .collect();
                v_flex()
                    .id("issue-suggestions")
                    .max_h(rems(14.))
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            }

            SuggestState::NoCapacity => div()
                .px_4()
                .py_2()
                .text_xs()
                .text_color(ui::muted())
                .child(language::text(cx, "issues.suggest.empty.full"))
                .into_any_element(),

            SuggestState::Error(key) => div()
                .px_4()
                .py_2()
                .text_xs()
                .text_color(ui::warning())
                .child(language::text(cx, key))
                .into_any_element(),
        };

        v_flex().flex_none().child(panel_header).child(body)
    }

    /// Renders one AI-recommended issue row. Returns `AnyElement` (owned,
    /// `'static`) so callers can collect rows into a `Vec` without holding a
    /// borrow on `cx` through the iterator's closure.
    fn render_suggest_row(
        &self,
        rec: &Recommendation,
        ix: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Prefer the heartbeat-fetched open issues for the title lookup; fall
        // back to whatever the browsing stage currently shows.
        let title = self
            .heartbeat_issues
            .iter()
            .find(|i| i.number == rec.number)
            .or_else(|| {
                if let Stage::Listed(issues) = &self.stage {
                    issues.iter().find(|i| i.number == rec.number)
                } else {
                    None
                }
            })
            .map(|i| i.title.clone())
            .unwrap_or_else(|| format!("#{}", rec.number));

        let number = rec.number;
        let reason = rec.reason.clone();
        let toplevel = self.toplevel.clone();

        h_flex()
            .id(("suggest-row", ix))
            .px_4()
            .py(rems(5. / 16.))
            .gap_2()
            .items_start()
            .hover(|s| s.bg(ui::surface_hover()))
            .child(
                div()
                    .flex_none()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(11.5))
                    .text_color(ui::accent())
                    .pt(px(1.))
                    .child(format!("#{number}")),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        div()
                            .truncate()
                            .text_size(rems(12. / 16.))
                            .text_color(ui::fg())
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::muted())
                            .whitespace_normal()
                            .line_clamp(2)
                            .child(reason),
                    ),
            )
            .child(
                ActionButton::new(("suggest-work", ix))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Bot))
                    .tooltip(language::text(cx, "issues.suggest.work_on"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let tab_issues = IssueTabRegistry::tabs_for(&toplevel, cx);
                        if !can_launch(number, &tab_issues, this.suggest_settings.max_threads)
                            || !matches!(&this.suggest_state, SuggestState::Ready(recs) if recs.iter().any(|r| r.number == number))
                        {
                            return;
                        }
                        let issue = this
                            .heartbeat_issues
                            .iter()
                            .find(|i| i.number == number)
                            .cloned();
                        if let Some(issue) = issue {
                            if let SuggestState::Ready(recs) = &mut this.suggest_state {
                                recs.retain(|r| r.number != number);
                            }
                            this.work_on(&issue, window, cx);
                            cx.notify();
                        }
                    })),
            )
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Rendering: issue list

    /// A quiet line with an icon: the states that have nothing to list.
    fn empty(icon: IconName, text: String) -> AnyElement {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .py_8()
            .gap_2()
            .child(Icon::new(icon).text_color(ui::faint()))
            .child(
                div()
                    .max_w(rems(420. / 16.))
                    .text_center()
                    .whitespace_normal()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(text),
            )
            .into_any_element()
    }

    /// `gh`'s own message, and what to do about it, for a failed read.
    fn render_failure(error: &GhError, cx: &App) -> AnyElement {
        let (title, hint, detail) = match error {
            GhError::NotLoggedIn => (
                language::text(cx, "issues.error.not_logged_in"),
                language::text(cx, "issues.error.not_logged_in_hint"),
                "gh auth login".to_string(),
            ),
            GhError::Other(message) => (
                language::text(cx, "issues.error.failed"),
                language::text(cx, "issues.error.failed_hint"),
                message.clone(),
            ),
        };
        ui::card()
            .flex_none()
            .mx_4()
            .my_4()
            .p_3()
            .gap_2()
            .border_color(ui::warning().opacity(0.35))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .xsmall()
                            .text_color(ui::warning()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(ui::fg())
                            .child(title),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .text_color(ui::muted())
                    .child(hint),
            )
            .child(
                div()
                    .p_2()
                    .rounded_md()
                    .bg(ui::well())
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .whitespace_normal()
                    .text_color(ui::muted())
                    .child(detail),
            )
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        // Add an extra "load more" row when we may have fetched up to the limit.
        let maybe_more = !self.loading && self.loaded_total >= self.gh_limit as usize;
        let extra = if maybe_more { 1 } else { 0 };
        let row_count = self.rows.len() + extra;

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                uniform_list(
                    "issues-list",
                    row_count,
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .py_2()
                .track_scroll(&self.scroll),
            )
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        // The final extra row is the "load more" button.
        if ix == self.rows.len() {
            return h_flex()
                .id(("load-more-row", 0usize))
                .h(rems(ROW_HEIGHT / 16.))
                .justify_center()
                .items_center()
                .child(
                    ActionButton::new("load-more")
                        .ghost()
                        .xsmall()
                        .label(language::text(cx, "issues.load_more"))
                        .disabled(self.loading)
                        .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                )
                .into_any_element();
        }

        let Some((issue, progress)) = self.rows.get(ix) else {
            return div().into_any_element();
        };
        let light = themes::palette(|p| p.light);
        let why = self.progress_reason(progress, cx);
        let active = why.is_some();
        let (state_icon, state_tone) = match issue.state {
            IssueState::Open => (IconName::CircleDot, ui::success()),
            IssueState::Closed => (IconName::CircleCheck, ui::purple()),
        };
        let shown = issue.labels.iter().take(ROW_LABELS);
        let hidden = issue.labels.len().saturating_sub(ROW_LABELS);
        let age = relative_time(self.now_ms, self.age_ms(issue), &|key| {
            language::text(cx, key)
        });
        let assignee = issue.assignees.first().cloned();
        let url = issue.url.clone();
        let number = issue.number;
        let hint = why.clone();
        h_flex()
            .id(("issue-row", ix))
            .relative()
            .w_full()
            .h(rems(ROW_HEIGHT / 16.))
            .px_3()
            .gap_2()
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(ui::surface_hover()))
            .when(active, |d| d.bg(ui::accent().opacity(0.06)))
            .when(active, |d| d.child(ui::accent_bar()))
            .on_click(cx.listener(move |this, _, window, cx| {
                let issue = this
                    .rows
                    .iter()
                    .find(|(issue, _)| issue.number == number)
                    .map(|(issue, _)| issue.clone());
                if let Some(issue) = issue {
                    this.work_on(&issue, window, cx);
                }
            }))
            .tooltip(move |window, cx| {
                let tip = match &hint {
                    Some(why) => format!("{}\n{why}", language::text(cx, "issues.action.work_on")),
                    None => language::text(cx, "issues.action.work_on"),
                };
                ui::tooltip(tip).build(window, cx)
            })
            .child(Icon::new(state_icon).xsmall().text_color(state_tone))
            .child(
                div()
                    .flex_none()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(11.5))
                    .text_color(ui::muted())
                    .child(format!("#{number}")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(ui::fg())
                    .child(issue.title.clone()),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .children(shown.map(|label| label_chip(label, light)))
                    .when(hidden > 0, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(rems(10.5 / 16.))
                                .text_color(ui::faint())
                                .child(format!("+{hidden}")),
                        )
                    }),
            )
            .when_some(why, |d, why| {
                d.child(
                    h_flex()
                        .id(("issue-progress", ix))
                        .flex_none()
                        .min_w_0()
                        .max_w(rems(180. / 16.))
                        .gap_1()
                        .child(
                            Icon::new(IconName::GitBranch)
                                .xsmall()
                                .text_color(ui::accent()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(rems(10.5 / 16.))
                                .text_color(ui::accent())
                                .child(why.clone()),
                        )
                        .tooltip(move |window, cx| ui::tooltip(why.clone()).build(window, cx)),
                )
            })
            .when_some(assignee, |d, login| {
                let initials = gentle_core::git::log::initials(&login);
                d.child(
                    div()
                        .id(("issue-assignee", ix))
                        .size(rems(18. / 16.))
                        .flex_none()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(ui::raised())
                        .border_1()
                        .border_color(ui::border())
                        .text_size(rems(9. / 16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui::muted())
                        .child(initials)
                        .tooltip(move |window, cx| ui::tooltip(login.clone()).build(window, cx)),
                )
            })
            .child(
                div()
                    .flex_none()
                    .w(rems(52. / 16.))
                    .whitespace_nowrap()
                    .text_right()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(11.))
                    .text_color(ui::faint())
                    .child(age),
            )
            .child(
                ActionButton::new(("issue-open", ix))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::ExternalLink))
                    .tooltip(language::text(cx, "issues.action.open_on_github"))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        cx.open_url(&url);
                    }),
            )
            .into_any_element()
    }

    /// The age a row shows: when the issue last changed, else when it opened.
    fn age_ms(&self, issue: &Issue) -> i64 {
        model::rfc3339_ms(&issue.updated_at)
            .or_else(|| model::rfc3339_ms(&issue.created_at))
            .unwrap_or(self.now_ms)
    }

    fn render_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let issues_body = self.render_issues_body(cx);
        if self.suggest_enabled {
            v_flex()
                .flex_1()
                .min_h_0()
                .child(self.render_suggest_panel(cx))
                .child(issues_body)
                .into_any_element()
        } else {
            issues_body
        }
    }

    fn render_issues_body(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.stage {
            Stage::Reading => h_flex()
                .flex_1()
                .justify_center()
                .py_8()
                .gap_2()
                .text_sm()
                .text_color(ui::muted())
                .child(Spinner::new().small().color(ui::muted()))
                .child(language::text(cx, "issues.loading"))
                .into_any_element(),
            Stage::NotARepository => Self::empty(
                IconName::FolderGit,
                language::text(cx, "issues.empty.not_a_repository"),
            ),
            Stage::NotOnGitHub(None) => Self::empty(
                IconName::Globe,
                language::text(cx, "issues.empty.no_remote"),
            ),
            Stage::NotOnGitHub(Some(remote)) => v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .py_8()
                .gap_2()
                .child(Icon::new(IconName::Globe).text_color(ui::faint()))
                .child(
                    div()
                        .text_sm()
                        .text_color(ui::muted())
                        .child(language::text(cx, "issues.empty.remote_not_github")),
                )
                .child(
                    div()
                        .max_w(rems(420. / 16.))
                        .truncate()
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(11.5))
                        .text_color(ui::faint())
                        .child(remote.clone()),
                )
                .into_any_element(),
            Stage::Disabled => Self::empty(
                IconName::CircleSlash,
                language::text(cx, "issues.empty.disabled"),
            ),
            Stage::Failed(error) => Self::render_failure(error, cx),
            Stage::Listed(_)
                if self.rows.is_empty() && self.loaded_total < self.gh_limit as usize =>
            {
                let key = if self.query.trim().is_empty() {
                    filter_empty_key(self.filter)
                } else {
                    "issues.empty.no_match"
                };
                Self::empty(IconName::CircleDot, language::text(cx, key))
            }
            Stage::Listed(_) => self.render_list(cx),
        }
    }
}

// ---------------------------------------------------------------------------
// Free helpers

/// The pane's name: the repository when it is on GitHub, else the folder.
fn title_for(github: Option<&(String, String)>, cwd: &std::path::Path) -> String {
    match github {
        Some((owner, repo)) => format!("Issues · {owner}/{repo}"),
        None => match cwd.file_name() {
            Some(name) => format!("Issues · {}", name.to_string_lossy()),
            None => "Issues".to_string(),
        },
    }
}

/// A label as GitHub shows it: its color's tint behind, its text readable.
fn label_chip(label: &Label, light: bool) -> Div {
    let ink = model::label_ink(&label.color, light);
    h_flex()
        .flex_none()
        .px_1p5()
        .py(px(1.))
        .rounded_md()
        .whitespace_nowrap()
        .text_size(rems(10.5 / 16.))
        .text_color(ink)
        .bg(ink.opacity(0.14))
        .border_1()
        .border_color(ink.opacity(0.24))
        .child(label.name.clone())
}

impl Render for IssuesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("IssuesView");
        let body = self.render_body(cx);
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .child(self.render_header(cx))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, Stage, read, title_for};
    use crate::features::backend::Folder;
    use crate::features::git;
    use gentle_core::git::issues;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// A folder of its own under the temp dir, removed by the caller.
    fn folder(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gs-issues-{test}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A fresh repository under the temp folder, `None` without git.
    fn repository(test: &str) -> Option<PathBuf> {
        if pi_rpc::command("git").arg("--version").output().is_err() {
            return None;
        }
        let dir = folder(test);
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "t@example.com"][..],
            &["config", "user.name", "T"][..],
            &["config", "commit.gpgsign", "false"][..],
        ] {
            git::run(&Folder::here(&dir), args).unwrap();
        }
        Some(dir)
    }

    /// The pane's name: the repository when there is one, else the folder.
    #[test]
    fn the_name_is_the_repository_or_the_folder() {
        let folder = PathBuf::from("/work/shop");
        assert_eq!(
            title_for(Some(&("o".into(), "r".into())), &folder),
            "Issues · o/r"
        );
        assert_eq!(title_for(None, &folder), "Issues · shop");
    }

    /// A folder that is no repository at all says so, and lists nothing: the
    /// remote is never asked for.
    #[test]
    fn a_folder_outside_a_repository_says_so() {
        let dir = folder("plain");
        let read = read(dir.clone(), Filter::Open, issues::LIMIT, false);
        assert!(matches!(read.stage, Stage::NotARepository));
        assert!(read.github.is_none());
        assert!(read.branches.is_empty());
        assert_eq!(read.toplevel, dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repository whose only remote is not on GitHub says which remote it
    /// read, instead of asking `gh` about a repository it can't have.
    #[test]
    fn a_repository_off_github_names_its_remote() {
        let Some(dir) = repository("remote") else {
            return;
        };
        git::run(
            &Folder::here(&dir),
            &["remote", "add", "origin", "https://gitlab.com/o/r.git"],
        )
        .unwrap();
        let read = read(dir.clone(), Filter::Open, issues::LIMIT, false);
        assert!(
            matches!(
                read.stage,
                Stage::NotOnGitHub(Some(ref remote)) if remote == "https://gitlab.com/o/r.git"
            ),
            "the remote read is named"
        );
        assert!(read.github.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With a GitHub remote the pane resolves `owner/repo` before it asks
    /// `gh` anything, and whatever `gh` answers ends in one of the pane's
    /// states: never a half-read list.
    #[test]
    fn a_github_remote_resolves_its_owner_and_repository() {
        let Some(dir) = repository("github") else {
            return;
        };
        git::run(
            &Folder::here(&dir),
            &["remote", "add", "origin", "git@github.com:o/r.git"],
        )
        .unwrap();
        let read = read(dir.clone(), Filter::Open, issues::LIMIT, false);
        assert_eq!(
            read.github,
            Some(("o".to_string(), "r".to_string())),
            "owner/repo comes from the main remote"
        );
        assert!(
            matches!(
                read.stage,
                Stage::Listed(_) | Stage::Disabled | Stage::Failed(_)
            ),
            "a read past the remote ends in one of its states"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_json_list_recovers_through_repo_api_without_including_prs() {
        let issues = super::list_issues("o/r", Filter::Open, 200, true, |args| {
            match args[0] {
                "issue" => Ok("warning: invalid response".into()),
                "api" => {
                    assert!(args[1].starts_with("repos/o/r/issues?state=open"));
                    Ok(r#"[{"number":2,"pull_request":{}},{"number":3,"title":"Fix","state":"open","body":"details","html_url":"https://github.com/o/r/issues/3","user":{"login":"sam"},"created_at":"a","updated_at":"b"}]"#.into())
                }
                _ => unreachable!(),
            }
        }).unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].url, "https://github.com/o/r/issues/3");
        assert_eq!(issues[0].author.as_deref(), Some("sam"));
        assert_eq!(issues[0].body.as_deref(), Some("details"));
    }

    #[test]
    fn a_suggestion_cannot_launch_twice_or_after_another_tab_takes_the_last_slot() {
        assert!(super::can_launch(3, &[1], 2));
        assert!(!super::can_launch(3, &[1, 3], 5));
        assert!(!super::can_launch(3, &[1, 2], 2));
    }

    /// At full capacity (all agent tabs taken) no analysis input is produced,
    /// even when candidates are available. This is validated by the snapshot's
    /// available == 0 path in prepare_analysis.
    #[test]
    fn no_capacity_means_no_analysis() {
        use gentle_core::git::issue_heartbeat::{
            DEFAULT_MAX_THREADS, available_threads, build_snapshot,
        };
        use gentle_core::git::issues::{Issue, State};
        let issues: Vec<Issue> = (1..=3)
            .map(|n| Issue {
                number: n,
                title: format!("Issue {n}"),
                state: State::Open,
                labels: Vec::new(),
                assignees: Vec::new(),
                author: None,
                created_at: String::new(),
                updated_at: String::new(),
                url: format!("https://github.com/o/r/issues/{n}"),
                pull_requests: Vec::new(),
                body: None,
            })
            .collect();
        // Fill all slots with tabs.
        let tab_issues: Vec<u64> = (1..=DEFAULT_MAX_THREADS as u64 + 2).collect();
        let snap = build_snapshot(
            &issues,
            &[],
            &tab_issues,
            &Default::default(),
            DEFAULT_MAX_THREADS,
        );
        assert_eq!(
            snap.available, 0,
            "must report no capacity when all slots taken"
        );
        assert_eq!(available_threads(DEFAULT_MAX_THREADS, tab_issues.len()), 0);
    }

    /// The same prompt + toplevel + locale + candidates must hash to the same
    /// key so unchanged heartbeat input is correctly skipped.
    #[test]
    fn unchanged_snapshot_produces_same_cache_key() {
        let repo = std::path::Path::new("/repo");
        let key1 = super::snapshot_key("prompt", repo, "en", &[1, 2, 3]);
        let key2 = super::snapshot_key("prompt", repo, "en", &[1, 2, 3]);
        assert_eq!(key1, key2);

        let key3 = super::snapshot_key("prompt", repo, "en", &[1, 2, 4]);
        assert_ne!(key1, key3, "different candidates must yield different keys");

        let key4 = super::snapshot_key("other prompt", repo, "en", &[1, 2, 3]);
        assert_ne!(key1, key4, "different prompts must yield different keys");
    }
}
