//! The Issues pane: a GitHub repository's issues, read with the GitHub CLI
//! in the workspace folder, with the ones already being worked on marked.
//!
//! The folder is looked for a repository whose main remote is on GitHub
//! (`git remote -v`, `gentle_core::git::avatar::github_repo`); then `gh` says
//! whether the repository has issues and lists them. Local branches are read
//! so an issue a branch names shows as in progress
//! (`gentle_core::git::issues::progress`), and clicking one opens an agent tab
//! that works on it. Every `gh` call runs off the UI thread.

pub(crate) mod model;

use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gentle_core::git::avatar::github_repo;
use gentle_core::git::issues::{
    self, Filter, GhError, Issue, Label, Progress, State as IssueState, agent_prompt, enabled_args,
    list_args, parse_enabled, parse_issues,
};
use gentle_core::sessions::relative_time;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::backend::Folder;
use crate::features::git::{self, gh};
use crate::shared::button::ActionButton;
use crate::shared::language;
use crate::shared::pane::AskAgent;
use crate::shared::themes;
use crate::shared::ui;

/// The pane's row height (px at 100%).
const ROW_HEIGHT: f32 = 46.;
/// Labels a row shows before the rest are counted.
const ROW_LABELS: usize = 3;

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

/// One read of the pane, all of it off the UI thread.
struct Read {
    toplevel: PathBuf,
    /// `(owner, repository)`, when the main remote is on GitHub.
    github: Option<(String, String)>,
    branches: Vec<String>,
    stage: Stage,
}

/// The pane's read: the repository, its local branches, then `gh`.
fn read(cwd: PathBuf, filter: Filter) -> Read {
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
    let stage = match gh::run(&toplevel, &gh::args(&enabled_args())) {
        Ok(answer) if parse_enabled(&answer) == Some(false) => Stage::Disabled,
        Err(error) => Stage::Failed(error),
        Ok(_) => match gh::run(&toplevel, &gh::args(&list_args(filter))) {
            Ok(answer) => match parse_issues(&answer) {
                Ok(issues) => Stage::Listed(issues),
                Err(message) => Stage::Failed(GhError::Other(message)),
            },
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

pub struct IssuesView {
    /// The folder the pane was opened in.
    cwd: PathBuf,
    /// The repository's top level, or `cwd` outside one.
    toplevel: PathBuf,
    github: Option<(String, String)>,
    stage: Stage,
    branches: Vec<String>,
    /// The issues the workspace's agent tabs were opened from.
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
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    _read: Task<()>,
    _subscriptions: Vec<Subscription>,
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
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            _read: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.refresh(&[], cx);
        this
    }

    /// Read the issues again, marking those the workspace's agent tabs were
    /// opened from (`tab_issues`) as being worked on.
    pub fn refresh(&mut self, tab_issues: &[u64], cx: &mut Context<Self>) {
        self.tab_issues = tab_issues.to_vec();
        self.loading = true;
        let cwd = self.cwd.clone();
        let filter = self.filter;
        self._read = cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { read(cwd, filter) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.toplevel = read.toplevel;
                this.github = read.github;
                this.branches = read.branches;
                this.stage = read.stage;
                this.now_ms = now_ms();
                this.relayout();
                cx.notify();
            });
        });
        cx.notify();
    }

    /// The tab and pane label: `Issues · <owner/repository>`.
    pub fn title(&self) -> SharedString {
        title_for(self.github.as_ref(), &self.cwd).into()
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        let tab_issues = self.tab_issues.clone();
        self.refresh(&tab_issues, cx);
    }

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
        h_flex()
            .flex_none()
            .h(rems(38. / 16.))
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
                d.child(ui::chip(format!("{owner}/{repo}"), ui::muted()).flex_shrink_0())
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
                        let tab_issues = this.tab_issues.clone();
                        this.refresh(&tab_issues, cx);
                    })),
            )
    }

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
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                uniform_list(
                    "issues-list",
                    self.rows.len(),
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
            Stage::Listed(_) if self.rows.is_empty() => {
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
        let read = read(dir.clone(), Filter::Open);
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
        let read = read(dir.clone(), Filter::Open);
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
        let read = read(dir.clone(), Filter::Open);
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
}
