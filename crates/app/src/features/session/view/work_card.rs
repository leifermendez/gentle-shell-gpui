//! The floating issue and pull request card: it docks below the todo island
//! and follows the issue or pull request the conversation is about, from its
//! branch to the merge. Folded, it is its header row alone.

use std::path::PathBuf;
use std::time::Duration;

use gentle_core::git::avatar::github_repo;
use gentle_core::git::issues::{self, Issue, Mention};
use gentle_core::git::pull_request::{
    self, Check, CheckState, Checks, PullRequest, Review, Stage, Status, Track,
};
use gentle_core::git::work_subjects::{self, Record, Seen};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::todo_island::{TODO_TOP, todo_left};
use crate::features::backend::Folder;
use crate::features::git;
use crate::features::issues::model::main_remote;
use crate::features::session::SessionView;
use crate::shared::button::ActionButton;
use crate::shared::{data_dir, language, ui};

/// How often an open pull request with pending checks is read again.
const POLL: Duration = Duration::from_secs(30);
/// The card's width at 100 %; a narrower pane narrows it.
const CARD_W: f32 = 400.;
/// Air between the todo island and the card.
const CARD_GAP: f32 = 8.;
/// Checks listed before the rest fold into "+N more".
const CARD_CHECKS: usize = 5;
/// Chips shown above the card (the newest, and the one shown); the rest
/// fold into "+N more".
const CARD_CHIPS: usize = 5;
/// The records' folder under the app's data folder.
const RECORDS: &str = "work-cards";

impl SessionView {
    /// The tab was opened by an agent prompt about a GitHub issue (the
    /// Issues pane's): its card follows that issue.
    pub(crate) fn set_opened_from_issue(&mut self, issue: Option<u64>) {
        self.git.work.opened_from_issue = issue;
    }

    /// What the card shows: the record's selected issue or pull request,
    /// else its newest.
    fn tab_subject(&self) -> Option<Mention> {
        self.git.work.record.current()
    }

    /// The issue the card shows: the one it follows, or the one its pull
    /// request closes.
    fn card_issue(&self) -> Option<u64> {
        let work = &self.git.work;
        match work.read_for.as_ref()?.1 {
            Mention::Issue(number) => Some(number),
            Mention::PullRequest(_) => work.pull_request.as_ref()?.closing_issues.first().copied(),
        }
    }

    /// The tab's branch when it is the card's issue's branch: another branch
    /// says nothing about this issue's work.
    fn card_branch(&self, issue: Option<u64>) -> Option<&str> {
        self.tab_branch()
            .filter(|branch| issue.is_some_and(|n| pull_request::on_issue_branch(branch, n)))
    }

    fn tab_branch(&self) -> Option<&str> {
        self.git.snapshot.as_ref().and_then(|s| s.branch.as_deref())
    }

    /// Where the conversation's record is kept: the app's data folder (tests
    /// name their own, or keep it in memory).
    fn records_dir(&self) -> Option<PathBuf> {
        if cfg!(test) {
            return self.git.work.records_dir.clone();
        }
        data_dir::app().map(|dir| dir.join(RECORDS))
    }

    /// Once the conversation has a session file, read the record an earlier
    /// run kept for it, and keep what was gathered meanwhile. After a reset
    /// the previous conversation's file is not this one's: it waits for the
    /// backend to name the new one.
    fn prepare_record(&mut self, cx: &mut Context<Self>) {
        let work = &self.git.work;
        let path = self
            .session_file()
            .filter(|file| {
                self.backend.pending_session.is_some() || work.stale_file.as_ref() != Some(file)
            })
            .and_then(|file| work_subjects::record_name(&file))
            .and_then(|name| Some(self.records_dir()?.join(name)));
        if path == work.record_path {
            return;
        }
        let work = &mut self.git.work;
        // Another file is another conversation's record: start it afresh.
        if std::mem::replace(&mut work.record_path, path.clone()).is_some() {
            work.record = Record::default();
            work.scanner = Default::default();
            work.pending.clear();
        }
        work.save_gen += 1;
        work.saving = false;
        work.loading = path.is_some();
        let Some(path) = path else {
            return;
        };
        work.stale_file = None;
        cx.spawn(async move |this, cx| {
            let read = path.clone();
            let stored = cx
                .background_executor()
                .spawn(async move { work_subjects::load(&read) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let work = &mut this.git.work;
                if work.record_path.as_ref() != Some(&path) {
                    return;
                }
                work.loading = false;
                let gathered = std::mem::replace(&mut work.record, stored);
                if gathered != Record::default() {
                    work.record.merge(gathered);
                    this.save_work(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Add to the record what the conversation's new items point at: the
    /// user's messages, the agent's `gh` and `git` commands, and links. A
    /// link or `--repo` counts only for the folder's own repository, read
    /// the first time one comes up.
    fn scan_work(&mut self, cx: &mut Context<Self>) {
        let work = &mut self.git.work;
        let mut seen = std::mem::take(&mut work.pending);
        if let Some(number) = work.opened_from_issue.take() {
            seen.push(Seen {
                mention: Mention::Issue(number),
                user: None,
                repo: None,
            });
        }
        seen.extend(work.scanner.scan(&self.transcript.items));
        if seen.is_empty() {
            return;
        }
        let repo = match &work.repo {
            Some(repo) => repo.clone(),
            None if seen.iter().any(|s| s.repo.is_some()) => {
                work.pending = seen;
                self.read_repo(cx);
                return;
            }
            None => None,
        };
        let repo = repo
            .as_ref()
            .map(|(owner, name)| (owner.as_str(), name.as_str()));
        seen.retain(|s| s.in_repo(repo) && !work.rejected.contains(&s.mention.number()));
        if work.record.absorb(&seen) {
            self.save_work(cx);
        }
    }

    /// Read the folder's GitHub repository from its main remote (`origin`,
    /// else the first), as the Issues pane does.
    fn read_repo(&mut self, cx: &mut Context<Self>) {
        if self.git.work.reading_repo {
            return;
        }
        self.git.work.reading_repo = true;
        let cwd = self.cwd.clone();
        cx.spawn(async move |this, cx| {
            let repo = cx
                .background_executor()
                .spawn(async move {
                    let folder = Folder::here(cwd);
                    let remote_v = git::run(&folder, &["remote", "-v"]).unwrap_or_default();
                    main_remote(&remote_v).as_deref().and_then(github_repo)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.git.work.reading_repo = false;
                this.git.work.repo = Some(repo);
                cx.notify();
            });
        })
        .detach();
    }

    /// Write the record to its file, off the main thread: one writer at a
    /// time, which writes the latest record until nothing changed since.
    fn save_work(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.git.work.record_path.clone() else {
            return;
        };
        self.git.work.dirty = true;
        if self.git.work.saving {
            return;
        }
        self.git.work.saving = true;
        let generation = self.git.work.save_gen;
        cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, _| {
                    let work = &mut this.git.work;
                    // Another conversation's record: its own writer saves it.
                    if work.save_gen != generation {
                        return None;
                    }
                    if !work.dirty {
                        work.saving = false;
                        return None;
                    }
                    work.dirty = false;
                    Some(work.record.clone())
                });
                let Ok(Some(record)) = next else {
                    break;
                };
                let path = path.clone();
                // A record that cannot be written stays in memory for this run.
                cx.background_executor()
                    .spawn(async move {
                        let _ = work_subjects::save(&path, &record);
                    })
                    .await;
            }
        })
        .detach();
    }

    /// Show `mention`, one of the conversation's.
    fn select_work(&mut self, mention: Mention, cx: &mut Context<Self>) {
        if self.git.work.record.select(mention) {
            self.save_work(cx);
            cx.notify();
        }
    }

    /// Remove `mention` from the conversation's card: it stays out until a
    /// later message names it.
    fn remove_work(&mut self, mention: Mention, cx: &mut Context<Self>) {
        let users = self.git.work.scanner.users();
        if self.git.work.record.remove(mention, users) {
            self.save_work(cx);
            cx.notify();
        }
    }

    /// Read the card's issue, pull request and commits once per branch and
    /// subject: another branch (or subject) starts from nothing and reads
    /// again.
    fn ensure_work(&mut self, cx: &mut Context<Self>) {
        if self.is_remote() {
            return;
        }
        self.prepare_record(cx);
        if self.git.work.loading {
            return;
        }
        self.scan_work(cx);
        self.ensure_factory_receipts(cx);
        let (Some(subject), Some(branch)) = (self.tab_subject(), self.tab_branch()) else {
            return;
        };
        let key = (branch.to_string(), subject);
        let loaded = match subject {
            Mention::Issue(_) => self.git.work.issue.is_some(),
            Mention::PullRequest(_) => self.git.work.pull_request.is_some(),
        };
        if self.git.work.read_for.as_ref() == Some(&key)
            && (loaded || self.git.work.reading || self.git.work.read_failed)
        {
            return;
        }
        let work = &mut self.git.work;
        if work.read_for.as_ref() != Some(&key) {
            work.issue = None;
            work.pull_request = None;
            work.commits_ahead = 0;
            work.read_failed = false;
            work.retried = false;
        }
        work.read_for = Some(key);
        self.read_work(cx);
    }

    /// Only rendered local conversations with a confirmed run can start
    /// a read. A timer requests a redraw, never another network call itself.
    fn ensure_factory_receipts(&mut self, cx: &mut Context<Self>) {
        use gentle_core::run_panel::workflow::State;
        if cfg!(test) || self.git.work.receipt_read.is_some() {
            return;
        }
        let Some(run) = self.list.workflow() else {
            return;
        };
        let Some(base) = run.revision else { return };
        if matches!(run.state, State::Done | State::Reverted | State::Cleaned)
            && run.phases.iter().any(|p| p.receipt.is_some())
        {
            return;
        }
        let Some(repo) = &self.git.work.repo else {
            self.read_repo(cx);
            return;
        };
        let Some((owner, name)) = repo else { return };
        let Some((target, number)) = run.issue.split_once('#') else {
            return;
        };
        let Some((org, project)) = target.split_once('/') else {
            return;
        };
        if !owner.eq_ignore_ascii_case(org) || !name.eq_ignore_ascii_case(project) {
            return;
        }
        let Ok(number) = number.parse::<u64>() else {
            return;
        };
        let (owner, name) = (owner.clone(), name.clone());
        let cwd = self.cwd.clone();
        let snapshot = run.clone();
        self.git.work.receipt_read = Some(cx.spawn(async move |this, cx| {
            let updated = cx
                .background_executor()
                .spawn(async move {
                    let comments = git::gh::factory_receipts(&cwd, &owner, &name, number)?;
                    snapshot.with_receipts(&comments)
                })
                .await;
            let delay = if updated.is_some() {
                POLL * 2
            } else {
                POLL * 4
            };
            if let Some(updated) = updated {
                let _ = this.update(cx, |this, cx| {
                    if this.list.apply_receipts(base, updated) {
                        cx.notify();
                    }
                });
            }
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                this.git.work.receipt_read = None;
                cx.notify();
            });
        }));
    }

    /// Read again at turn end: the agent may have committed, pushed or
    /// opened the pull request since.
    pub(in crate::features::session) fn refresh_work(&mut self, cx: &mut Context<Self>) {
        if self.git.work.read_for.is_some() {
            self.git.work.read_failed = false;
            self.read_work(cx);
        }
    }

    fn read_work(&mut self, cx: &mut Context<Self>) {
        let Some((branch, subject)) = self.git.work.read_for.clone() else {
            return;
        };
        self.git.work.reading = true;
        self.git.work.seq += 1;
        let seq = self.git.work.seq;
        let cwd = self.cwd.clone();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { read_subject(&cwd, &branch, subject) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.git.work.seq != seq {
                    return;
                }
                this.git.work.reading = false;
                this.apply_subject_read(subject, read, cx);
            });
        })
        .detach();
    }

    /// Keep the card on a subject GitHub confirmed in this repository.
    /// A missing number, or one whose URL is another repository, leaves the
    /// conversation. A failed read keeps the title already shown.
    fn apply_subject_read(&mut self, subject: Mention, read: SubjectRead, cx: &mut Context<Self>) {
        if !cfg!(test) && read.missing {
            let discarded = {
                let work = &mut self.git.work;
                if !work.rejected.contains(&subject.number()) {
                    work.rejected.push(subject.number());
                }
                let discarded = work.record.discard(subject);
                work.issue = None;
                work.pull_request = None;
                work.read_for = None;
                discarded
            };
            if discarded {
                self.save_work(cx);
            }
            cx.notify();
            return;
        }
        if let Some(resolved) = read.resolved
            && resolved != subject
            && self.git.work.record.resolve(subject, resolved)
        {
            self.git.work.read_for = self
                .tab_branch()
                .map(|branch| (branch.to_string(), resolved));
            self.save_work(cx);
        }
        let loaded = match subject {
            Mention::Issue(_) => read.issue.is_some(),
            Mention::PullRequest(_) => read.pull_request.is_some(),
        };
        let retry = {
            let work = &mut self.git.work;
            if loaded {
                // A failed issue read keeps the title the card already shows.
                work.issue = read.issue.or(work.issue.take());
                work.pull_request = read.pull_request;
                work.commits_ahead = read.ahead;
                work.read_failed = false;
                false
            } else {
                work.issue = read.issue.or(work.issue.take());
                work.pull_request = read.pull_request.or(work.pull_request.take());
                let failed = work.issue.is_none() && work.pull_request.is_none();
                work.read_failed = failed;
                let retry = failed && !work.retried;
                if retry {
                    work.retried = true;
                }
                retry
            }
        };
        if retry {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.git.work.read_failed && !this.git.work.reading {
                        this.git.work.read_failed = false;
                        this.read_work(cx);
                    }
                });
            })
            .detach();
        }
        self.poll_work(cx);
        cx.notify();
    }

    /// While the pull request's checks are pending, read it again every
    /// [`POLL`]; one timer at a time, none once the checks settle.
    fn poll_work(&mut self, cx: &mut Context<Self>) {
        if !self.work_polls() || self.git.work.polling {
            return;
        }
        self.git.work.polling = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POLL).await;
            let _ = this.update(cx, |this, cx| {
                this.git.work.polling = false;
                if this.work_polls() {
                    this.read_work(cx);
                }
            });
        })
        .detach();
    }

    fn work_polls(&self) -> bool {
        self.git
            .work
            .pull_request
            .as_ref()
            .is_some_and(pull_request::polls)
    }

    fn toggle_work_card(&mut self, cx: &mut Context<Self>) {
        self.git.work.folded = !self.git.work.folded;
        cx.notify();
    }

    /// In the factory column the issue actions scroll with the timeline.
    /// On a smaller pane keep the floating card below the task island.
    pub(super) fn render_work_card(
        &mut self,
        rem_size: Pixels,
        below_island: bool,
        in_run: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.ensure_work(cx);
        let subject = self.tab_subject()?;
        // A folder outside git, or not yet read, has no branch to follow.
        self.tab_branch()?;
        // A pull request is shown once read: until then only its chip says so.
        let ready =
            !(matches!(subject, Mention::PullRequest(_)) && self.git.work.pull_request.is_none());
        let number = self.card_issue();
        let pane = self.pane_width.get() / f32::from(rems(1. / 16.).to_pixels(rem_size));
        let w = (pane - 32.).clamp(240., CARD_W);
        let top = below_island
            .then(|| self.todo_island_bottom())
            .flatten()
            .map_or(TODO_TOP, |bottom| bottom + CARD_GAP);
        let folded = self.git.work.folded;
        Some(
            v_flex()
                .id("work-card")
                .debug_selector(|| "work-card".into())
                .when(in_run, |d| d.w_full().flex_none())
                .when(!in_run, |d| {
                    d.absolute()
                        .top(rems(top / 16.))
                        .left(rems(todo_left(pane, w) / 16.))
                        .w(rems(w / 16.))
                        .shadow(vec![BoxShadow {
                            color: ui::backdrop().opacity(0.28),
                            offset: point(px(0.), px(10.)),
                            blur_radius: px(30.),
                            spread_radius: px(1.),
                            inset: false,
                        }])
                })
                .overflow_hidden()
                .rounded(rems(14. / 16.))
                .bg(ui::popover_bg())
                .border_1()
                .border_color(ui::border())
                .occlude()
                .child(self.render_work_chips(subject, ready, cx))
                .when(ready, |d| d.child(self.render_work_header(number, cx)))
                .when(ready && !folded, |d| {
                    d.child(self.render_work_body(number, cx))
                })
                .into_any_element(),
        )
    }

    /// The conversation's issues and pull requests, one chip each: a click
    /// shows it, its `×` removes it. The newest are shown, and `shown`.
    fn render_work_chips(
        &self,
        shown: Mention,
        above_header: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let subjects = &self.git.work.record.subjects;
        let mut chips: Vec<Mention> = subjects
            .iter()
            .skip(subjects.len().saturating_sub(CARD_CHIPS))
            .copied()
            .collect();
        if !chips.contains(&shown) {
            chips[0] = shown;
        }
        let hidden = subjects.len() - chips.len();
        h_flex()
            .flex_wrap()
            .gap(rems(6. / 16.))
            .px(rems(14. / 16.))
            .py(rems(8. / 16.))
            .when(above_header, |d| d.border_b_1().border_color(ui::border()))
            .children(
                chips
                    .into_iter()
                    .map(|mention| work_chip(mention, mention == shown, cx)),
            )
            .when(hidden > 0, |d| {
                d.child(
                    div()
                        .text_size(rems(12. / 16.))
                        .text_color(ui::muted())
                        .child(
                            language::text(cx, "issues.card.more")
                                .replace("{n}", &hidden.to_string()),
                        ),
                )
            })
    }

    /// "Issue #208 · title · Sin PR" or "PR #202 · title · Abierto": a click
    /// folds or unfolds the card.
    fn render_work_header(&self, number: Option<u64>, cx: &mut Context<Self>) -> impl IntoElement {
        let work = &self.git.work;
        let pr = work.pull_request.as_ref();
        let (label, shown, title, tone) = match pr {
            Some(pr) => ("issues.card.pr", pr.number, pr.title.clone(), pr_tone(pr)),
            None => (
                "issues.card.issue",
                number.unwrap_or_default(),
                work.issue
                    .as_ref()
                    .map(|i| i.title.clone())
                    .unwrap_or_default(),
                issue_tone(work.issue.as_ref()),
            ),
        };
        let (badge_key, badge_tone) = match pr {
            None => ("issues.card.badge.no_pr", ui::warning()),
            Some(pr) => match (pr.state, pr.draft) {
                (pull_request::State::Merged, _) => ("issues.card.badge.merged", ui::purple()),
                (pull_request::State::Closed, _) => ("issues.card.badge.closed", ui::danger()),
                (_, true) => ("issues.card.badge.draft", ui::muted()),
                _ => ("issues.card.badge.open", ui::success()),
            },
        };
        let folded = work.folded;
        let tip = if folded {
            "issues.card.show"
        } else {
            "issues.card.hide"
        };
        let open_url = pr
            .map(|pr| pr.url.clone())
            .or_else(|| work.issue.as_ref().map(|issue| issue.url.clone()))
            .filter(|url| !url.is_empty());
        h_flex()
            .id("work-card-header")
            .debug_selector(|| "work-card-header".into())
            .gap(rems(10. / 16.))
            .pl(rems(14. / 16.))
            .pr(rems(12. / 16.))
            .py(rems(11. / 16.))
            .cursor_pointer()
            .hover(|d| d.bg(ui::surface_hover().opacity(0.45)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_work_card(cx)))
            .tooltip(move |window, cx| Tooltip::new(language::text(cx, tip)).build(window, cx))
            .child(
                div()
                    .size(rems(28. / 16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(rems(8. / 16.))
                    .bg(tone.opacity(0.14))
                    .child(
                        Icon::new(if pr.is_some() {
                            IconName::GitCompare
                        } else {
                            IconName::CircleDot
                        })
                        .small()
                        .text_color(tone),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(rems(14. / 16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui::fg())
                    .child(language::text(cx, label)),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(12.))
                    .text_color(ui::muted())
                    .child(format!("#{shown}")),
            )
            .child(
                div()
                    .id("work-card-title")
                    .debug_selector(|| "work-card-title".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(rems(13. / 16.))
                    .text_color(ui::muted())
                    .when_some(
                        pr.map(|pr| pr.url.clone())
                            .or_else(|| work.issue.as_ref().map(|issue| issue.url.clone()))
                            .filter(|url| !url.is_empty()),
                        |d, url| {
                            d.cursor_pointer()
                                .tooltip(|window, cx| {
                                    Tooltip::new(language::text(cx, "issues.card.open_github"))
                                        .build(window, cx)
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    cx.open_url(&url);
                                })
                        },
                    )
                    .child(title),
            )
            .child(
                div()
                    .flex_none()
                    .h(rems(20. / 16.))
                    .px(rems(8. / 16.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .text_size(rems(11. / 16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(badge_tone)
                    .bg(badge_tone.opacity(0.14))
                    .child(language::text(cx, badge_key)),
            )
            .when_some(open_url, |d, url| {
                d.child(
                    ActionButton::new("work-card-github")
                        .debug_selector(|| "work-card-github".into())
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::ExternalLink))
                        .tooltip(language::text(cx, "issues.card.open_github"))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.open_url(&url);
                        }),
                )
            })
            .when_some(self.tab_subject(), |d, subject| {
                d.child(
                    ActionButton::new("work-card-remove")
                        .debug_selector(|| "work-card-remove".into())
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::X))
                        .tooltip(language::text(cx, "issues.card.remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_work(subject, cx);
                        })),
                )
            })
            .child(
                div()
                    .id("work-card-fold")
                    .debug_selector(|| "work-card-fold".into())
                    .child(
                        Icon::new(if folded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronUp
                        })
                        .small()
                        .text_color(ui::muted()),
                    ),
            )
    }

    fn render_work_body(&self, number: Option<u64>, cx: &mut Context<Self>) -> impl IntoElement {
        let work = &self.git.work;
        let pr = work.pull_request.as_ref();
        let branch = self.card_branch(number).map(str::to_string);
        let track = Track {
            issue: number,
            branch: branch.as_deref(),
            commits_ahead: work.commits_ahead,
            pull_request: pr,
        };
        let stages = pull_request::stages(&track);
        let issue_url = work.issue.as_ref().map(|issue| issue.url.clone());

        let mut body = v_flex()
            .border_t_1()
            .border_color(ui::border())
            .px(rems(14. / 16.))
            .pt(rems(12. / 16.))
            .pb(rems(14. / 16.))
            .gap(rems(12. / 16.));
        if let Some(pr) = pr {
            body = body.child(self.render_work_links(number, pr));
        }
        body = body.child(render_stages(&stages, &self.stage_details(number, cx), cx));
        body = match (pr, number) {
            (Some(pr), _) => body.child(render_checks(pr, cx)),
            (None, None) => body,
            (None, Some(number)) => body.child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .p(rems(10. / 16.))
                    .rounded(rems(10. / 16.))
                    .bg(ui::warning().opacity(0.12))
                    .child(
                        Icon::new(IconName::GitCompare)
                            .xsmall()
                            .text_color(ui::warning())
                            .mt(px(2.)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(rems(12.5 / 16.))
                            .text_color(ui::fg())
                            .child(
                                language::text(cx, "issues.card.no_pr")
                                    .replace("{n}", &number.to_string()),
                            ),
                    ),
            ),
        };

        let mut actions = h_flex().gap_2();
        match (pr, number) {
            (None, None) => {}
            (None, Some(number)) => {
                actions = actions.child(
                    ActionButton::new("work-card-create-pr")
                        .debug_selector(|| "work-card-create-pr".into())
                        .primary()
                        .small()
                        .flex_1()
                        .icon(Icon::new(IconName::GitCompare))
                        .label(language::text(cx, "issues.card.create_pr"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let prompt = pull_request::create_pr_prompt(number, branch.as_deref());
                            this.send_prompt(prompt, cx);
                        })),
                );
                if let Some(url) = issue_url {
                    actions = actions.child(link_button(
                        "work-card-view-issue",
                        IconName::CircleDot,
                        language::text(cx, "issues.card.view_issue"),
                        url,
                    ));
                }
            }
            (Some(pr), _) => {
                actions = actions
                    .child(link_button(
                        "work-card-open-pr",
                        IconName::GitCompare,
                        language::text(cx, "issues.card.open_pr"),
                        pr.url.clone(),
                    ))
                    .when(!pr.checks.is_empty(), |d| {
                        d.child(link_button(
                            "work-card-view-ci",
                            IconName::ListChecks,
                            language::text(cx, "issues.card.view_ci"),
                            pull_request::ci_url(pr),
                        ))
                    })
                    .when_some(issue_url, |d, url| {
                        d.child(link_button(
                            "work-card-issue",
                            IconName::CircleDot,
                            language::text(cx, "issues.card.issue"),
                            url,
                        ))
                    });
            }
        }
        body.child(actions)
    }

    /// The issue the pull request closes, if any (a click opens it), and its
    /// branch.
    fn render_work_links(&self, number: Option<u64>, pr: &PullRequest) -> impl IntoElement {
        let issue = self.git.work.issue.as_ref();
        let title = issue.map(|i| i.title.clone()).unwrap_or_default();
        let url = issue.map(|i| i.url.clone());
        h_flex()
            .gap_1p5()
            .min_w_0()
            .when_some(number, |d, number| {
                d.child(
                    link_chip()
                        .id("work-card-issue-link")
                        .flex_shrink(1.)
                        .when_some(url, |d, url| {
                            d.cursor_pointer()
                                .hover(|d| d.bg(ui::surface_hover()))
                                .on_click(move |_, _, cx| cx.open_url(&url))
                        })
                        .child(
                            Icon::new(IconName::CircleDot)
                                .xsmall()
                                .text_color(issue_tone(issue)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(12.))
                                .text_color(ui::muted())
                                .child(format!("#{number}")),
                        )
                        .child(div().min_w_0().truncate().child(title)),
                )
                .child(
                    Icon::new(IconName::ChevronRight)
                        .xsmall()
                        .text_color(ui::faint()),
                )
            })
            .child(
                link_chip()
                    .flex_shrink(1.)
                    .child(
                        Icon::new(IconName::GitBranch)
                            .xsmall()
                            .text_color(ui::muted()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.))
                            .child(pr.head.clone()),
                    ),
            )
    }

    /// The line under each stage's name: `#208`, the branch, `3 commits`,
    /// `6 · e68bc78`, `1 of 2`, the review's state, or a dash.
    fn stage_details(&self, number: Option<u64>, cx: &App) -> Vec<String> {
        let work = &self.git.work;
        let pr = work.pull_request.as_ref();
        let dash = || "—".to_string();
        let branch = pr.map(|pr| pr.head.as_str()).or(self.card_branch(number));
        let stages = pull_request::stages(&Track {
            issue: number,
            branch,
            commits_ahead: work.commits_ahead,
            pull_request: pr,
        });
        stages
            .iter()
            .map(|&(stage, _)| match stage {
                Stage::Issue => number.map_or_else(dash, |n| format!("#{n}")),
                Stage::Branch => branch.map_or_else(dash, str::to_string),
                Stage::Fix if work.commits_ahead > 0 => {
                    language::text(cx, "issues.card.detail.commits")
                        .replace("{n}", &work.commits_ahead.to_string())
                }
                Stage::Commits => match pr {
                    Some(pr) => match pr.head_oid.as_deref() {
                        Some(oid) => format!("{} · {}", pr.commits, &oid[..oid.len().min(7)]),
                        None => pr.commits.to_string(),
                    },
                    None => dash(),
                },
                Stage::Ci => match pr.map(|pr| Checks::of(&pr.checks)) {
                    Some(checks) if checks.total() > 0 => {
                        language::text(cx, "issues.card.detail.of")
                            .replace("{a}", &checks.passed.to_string())
                            .replace("{b}", &checks.total().to_string())
                    }
                    _ => dash(),
                },
                Stage::Review => match pr.map(|pr| pr.review) {
                    Some(Review::Approved) => language::text(cx, "issues.card.review.approved"),
                    Some(Review::ChangesRequested) => {
                        language::text(cx, "issues.card.review.changes")
                    }
                    Some(Review::Required) => language::text(cx, "issues.card.review.required"),
                    _ => dash(),
                },
                Stage::Merge if pr.is_some_and(|pr| pr.state == pull_request::State::Merged) => {
                    language::text(cx, "issues.card.badge.merged")
                }
                _ => dash(),
            })
            .collect()
    }
}

/// The stages side by side, each a bar over its name and a detail line: a
/// full bar done, half while it runs, red when it failed, gray ahead.
fn render_stages(stages: &[(Stage, Status)], details: &[String], cx: &App) -> AnyElement {
    h_flex()
        .w_full()
        .gap(rems(6. / 16.))
        .items_start()
        .children(
            stages
                .iter()
                .zip(details)
                .map(|(&(stage, status), detail)| {
                    let bar = h_flex()
                        .w_full()
                        .h(rems(4. / 16.))
                        .rounded_full()
                        .overflow_hidden()
                        .map(|d| match status {
                            Status::Done => d.bg(ui::success()),
                            Status::Failed => d.bg(ui::danger()),
                            Status::Waiting => d.bg(ui::border()),
                            Status::Active => d
                                .bg(ui::accent().opacity(0.2))
                                .child(div().w(relative(0.5)).h_full().bg(ui::accent())),
                        });
                    let detail_tone = match status {
                        Status::Active => ui::accent(),
                        Status::Failed => ui::danger(),
                        _ => ui::muted(),
                    };
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(rems(6. / 16.))
                        .child(bar)
                        .child(
                            div()
                                .text_size(rems(12. / 16.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui::fg())
                                .truncate()
                                .child(language::text(cx, stage_key(stage))),
                        )
                        .child(
                            div()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(11.))
                                .text_color(detail_tone)
                                .truncate()
                                .child(detail.clone()),
                        )
                }),
        )
        .into_any_element()
}

/// The pull request's checks in a framed list: failed and running first,
/// each with how long it ran or what it waits for.
fn render_checks(pr: &PullRequest, cx: &App) -> AnyElement {
    let frame = v_flex()
        .rounded(rems(10. / 16.))
        .border_1()
        .border_color(ui::border());
    if pr.checks.is_empty() {
        return frame
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(rems(12.5 / 16.))
                    .text_color(ui::muted())
                    .child(language::text(cx, "issues.card.no_checks")),
            )
            .into_any_element();
    }
    let counts = Checks::of(&pr.checks);
    let workflow = pr.checks[0].workflow.clone().filter(|first| {
        pr.checks
            .iter()
            .all(|check| check.workflow.as_ref() == Some(first))
    });
    let heading = match workflow {
        Some(workflow) => format!("CI · {workflow}"),
        None => "CI".to_string(),
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let mut checks: Vec<&Check> = pr.checks.iter().collect();
    checks.sort_by_key(|check| check_rank(check.state));
    let hidden = checks.len().saturating_sub(CARD_CHECKS);
    frame
        .child(
            h_flex()
                .justify_between()
                .px_3()
                .pt_2()
                .pb_1()
                .font_family(ui::mono())
                .text_size(ui::code_rems(10.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui::muted())
                .child(heading.to_uppercase())
                .child(
                    language::text(cx, "issues.card.detail.of")
                        .replace("{a}", &counts.passed.to_string())
                        .replace("{b}", &counts.total().to_string())
                        .to_uppercase(),
                ),
        )
        .children(
            checks
                .into_iter()
                .take(CARD_CHECKS)
                .enumerate()
                .map(|(index, check)| {
                    let (icon, tone) = check_look(check.state);
                    let right = match check.state {
                        CheckState::Running => language::text(cx, "issues.card.check.running"),
                        CheckState::Pending => language::text(cx, "issues.card.check.pending"),
                        CheckState::Skipped => language::text(cx, "issues.card.check.skipped"),
                        _ => pull_request::check_duration_ms(check, now_ms)
                            .map(ui::format_duration)
                            .unwrap_or_default(),
                    };
                    h_flex()
                        .gap(rems(10. / 16.))
                        .px_3()
                        .py_2()
                        .when(index > 0, |d| d.border_t_1().border_color(ui::border()))
                        .child(Icon::new(icon).small().text_color(tone))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(12.))
                                .text_color(ui::fg())
                                .child(check.name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(12.))
                                .text_color(ui::muted())
                                .child(right),
                        )
                }),
        )
        .when(hidden > 0, |d| {
            d.child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(ui::border())
                    .text_size(rems(11.5 / 16.))
                    .text_color(ui::muted())
                    .child(
                        language::text(cx, "issues.card.more").replace("{n}", &hidden.to_string()),
                    ),
            )
        })
        .into_any_element()
}

/// A framed reference: the issue and the branch above the stages.
/// What one GitHub read found for the card's subject.
struct SubjectRead {
    issue: Option<Issue>,
    pull_request: Option<PullRequest>,
    ahead: usize,
    /// The subject GitHub confirmed. `gh issue view` also answers for a pull
    /// request, and the URL says which one it is.
    resolved: Option<Mention>,
    /// GitHub has no such number in this repository, or its URL is another
    /// repository's.
    missing: bool,
}

/// The issue and pull request of `subject`: an issue's pull request is the
/// latest one linked to close it, else the one of `branch` when it is the
/// issue's branch; a pull request's issue is the first it closes.
fn read_subject(cwd: &std::path::Path, branch: &str, subject: Mention) -> SubjectRead {
    let repo = folder_repo(cwd);
    let mut read = match subject {
        Mention::Issue(number) => read_issue(cwd, branch, number, repo.as_ref()),
        Mention::PullRequest(number) => read_pull_request(cwd, number, repo.as_ref()),
    };
    read.ahead = match (&read.pull_request, read.resolved.unwrap_or(subject)) {
        (None, Mention::Issue(n)) if pull_request::on_issue_branch(branch, n) => {
            git::commits_ahead(&Folder::here(cwd.to_path_buf()))
        }
        _ => 0,
    };
    read
}

fn folder_repo(cwd: &std::path::Path) -> Option<(String, String)> {
    let folder = Folder::here(cwd.to_path_buf());
    let remote_v = git::run(&folder, &["remote", "-v"]).unwrap_or_default();
    main_remote(&remote_v).as_deref().and_then(github_repo)
}

fn read_issue(
    cwd: &std::path::Path,
    branch: &str,
    number: u64,
    repo: Option<&(String, String)>,
) -> SubjectRead {
    let issue = match git::gh::issue_read(cwd, number) {
        Ok(issue) => issue,
        Err(gentle_core::git::issues::GhError::Other(message)) if issues::unresolved(&message) => {
            return SubjectRead {
                issue: None,
                pull_request: None,
                ahead: 0,
                resolved: None,
                missing: true,
            };
        }
        Err(_) => {
            return SubjectRead {
                issue: None,
                pull_request: None,
                ahead: 0,
                resolved: None,
                missing: false,
            };
        }
    };
    if !confirmed_url(&issue.url, repo) {
        return SubjectRead {
            issue: None,
            pull_request: None,
            ahead: 0,
            resolved: None,
            missing: repo.is_some(),
        };
    }
    let resolved = issues::github_url(&issue.url)
        .map(|(_, _, mention)| mention)
        .unwrap_or(Mention::Issue(number));
    let linked = issue.pull_requests.last().copied();
    let pull_request = match (resolved, linked) {
        (Mention::PullRequest(pr), _) => git::gh::pull_request(cwd, &pr.to_string()),
        (_, Some(pr)) => git::gh::pull_request(cwd, &pr.to_string()),
        (_, None) if pull_request::on_issue_branch(branch, number) => {
            git::gh::pull_request(cwd, branch)
        }
        _ => None,
    };
    let issue = matches!(resolved, Mention::Issue(_)).then_some(issue);
    SubjectRead {
        issue,
        pull_request,
        ahead: 0,
        resolved: Some(resolved),
        missing: false,
    }
}

fn read_pull_request(
    cwd: &std::path::Path,
    number: u64,
    repo: Option<&(String, String)>,
) -> SubjectRead {
    match git::gh::pull_request_read(cwd, &number.to_string()) {
        Ok(pull_request) => {
            if !confirmed_url(&pull_request.url, repo) {
                return SubjectRead {
                    issue: None,
                    pull_request: None,
                    ahead: 0,
                    resolved: None,
                    missing: repo.is_some(),
                };
            }
            let issue = pull_request
                .closing_issues
                .first()
                .copied()
                .and_then(|n| git::gh::issue(cwd, n));
            SubjectRead {
                issue,
                pull_request: Some(pull_request),
                ahead: 0,
                resolved: Some(Mention::PullRequest(number)),
                missing: false,
            }
        }
        Err(gentle_core::git::issues::GhError::Other(message))
            if pull_request::unresolved(&message) =>
        {
            // The number may be an issue the conversation called a pull request.
            read_issue(cwd, "", number, repo)
        }
        Err(_) => SubjectRead {
            issue: None,
            pull_request: None,
            ahead: 0,
            resolved: None,
            missing: false,
        },
    }
}

/// A successful read belongs to the folder's repository. An empty URL is
/// kept: some answers omit it, and the number was still found here. When the
/// folder's remote cannot be read, the `gh` answer from that folder stays:
/// dropping it left the card with a number and no title.
fn confirmed_url(url: &str, repo: Option<&(String, String)>) -> bool {
    if url.is_empty() {
        return true;
    }
    match repo {
        Some((owner, name)) => issues::url_in_repo(url, owner, name),
        None => true,
    }
}

/// One of the conversation's issues or pull requests: `#303` with its icon,
/// accented when the card shows it, and `×`.
fn work_chip(mention: Mention, shown: bool, cx: &mut Context<SessionView>) -> AnyElement {
    let (icon, kind, number) = match mention {
        Mention::Issue(n) => (IconName::CircleDot, "issue", n),
        Mention::PullRequest(n) => (IconName::GitCompare, "pr", n),
    };
    let chip = format!("work-chip-{kind}-{number}");
    let remove = format!("work-chip-remove-{kind}-{number}");
    let tone = if shown { ui::accent() } else { ui::muted() };
    h_flex()
        .id(SharedString::from(chip.clone()))
        .debug_selector(move || chip.clone())
        .flex_none()
        .h(rems(24. / 16.))
        .pl(rems(8. / 16.))
        .pr(rems(2. / 16.))
        .gap(rems(4. / 16.))
        .rounded(rems(7. / 16.))
        .border_1()
        .border_color(if shown { ui::accent() } else { ui::border() })
        .when(shown, |d| d.bg(ui::accent().opacity(0.12)))
        .cursor_pointer()
        .hover(|d| d.bg(ui::surface_hover()))
        .on_click(cx.listener(move |this, _, _, cx| this.select_work(mention, cx)))
        .child(Icon::new(icon).xsmall().text_color(tone))
        .child(
            div()
                .font_family(ui::mono())
                .text_size(ui::code_rems(12.))
                .text_color(ui::fg())
                .child(format!("#{number}")),
        )
        .child(
            ActionButton::new(SharedString::from(remove.clone()))
                .debug_selector(move || remove.clone())
                .ghost()
                .xsmall()
                .icon(Icon::new(IconName::X))
                .tooltip(language::text(cx, "issues.card.remove"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.remove_work(mention, cx);
                })),
        )
        .into_any_element()
}

fn link_chip() -> Div {
    h_flex()
        .min_w_0()
        .h(rems(24. / 16.))
        .px_2()
        .gap_1p5()
        .rounded(rems(7. / 16.))
        .border_1()
        .border_color(ui::border())
        .text_size(rems(13. / 16.))
        .text_color(ui::fg())
}

fn link_button(id: &'static str, icon: IconName, label: String, url: String) -> ActionButton {
    ActionButton::new(id)
        .debug_selector(move || id.to_string())
        .outline()
        .small()
        .flex_1()
        .icon(Icon::new(icon))
        .label(label)
        .on_click(move |_, _, cx| cx.open_url(&url))
}

fn issue_tone(issue: Option<&Issue>) -> Hsla {
    match issue.map(|issue| issue.state) {
        Some(issues::State::Closed) => ui::purple(),
        _ => ui::success(),
    }
}

fn pr_tone(pr: &PullRequest) -> Hsla {
    match (pr.state, pr.draft) {
        (pull_request::State::Merged, _) => ui::purple(),
        (pull_request::State::Closed, _) => ui::danger(),
        (_, true) => ui::muted(),
        _ => ui::success(),
    }
}

fn check_look(state: CheckState) -> (IconName, Hsla) {
    match state {
        CheckState::Passed => (IconName::Check, ui::success()),
        CheckState::Failed => (IconName::X, ui::danger()),
        CheckState::Running => (IconName::LoaderCircle, ui::accent()),
        CheckState::Pending => (IconName::Circle, ui::muted()),
        CheckState::Skipped => (IconName::CircleSlash, ui::muted()),
    }
}

fn check_rank(state: CheckState) -> u8 {
    match state {
        CheckState::Failed => 0,
        CheckState::Running => 1,
        CheckState::Pending => 2,
        CheckState::Passed => 3,
        CheckState::Skipped => 4,
    }
}

fn stage_key(stage: Stage) -> &'static str {
    match stage {
        Stage::Issue => "issues.card.stage.issue",
        Stage::Branch => "issues.card.stage.branch",
        Stage::Fix => "issues.card.stage.fix",
        Stage::PullRequest => "issues.card.stage.pull_request",
        Stage::Commits => "issues.card.stage.commits",
        Stage::Ci => "issues.card.stage.ci",
        Stage::Review => "issues.card.stage.review",
        Stage::Merge => "issues.card.stage.merge",
    }
}
