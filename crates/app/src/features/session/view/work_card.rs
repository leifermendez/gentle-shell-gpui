//! The floating issue and pull request card: a chip row at the top of the
//! conversation (the card folded) that unfolds into the card, which follows
//! the tab's issue from its branch to the merge of its pull request.

use std::time::Duration;

use gentle_core::git::issues::{self, Issue};
use gentle_core::git::pull_request::{
    self, Check, CheckState, Checks, PullRequest, Stage, Status, Track,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::git;
use crate::features::session::SessionView;
use crate::shared::button::ActionButton;
use crate::shared::language;
use crate::shared::ui;

/// How often an open pull request with pending checks is read again.
const POLL: Duration = Duration::from_secs(30);
/// The card's width at 100 %; a narrower pane narrows it.
const CARD_W: f32 = 360.;
/// The card's top: just below its chip row.
const CARD_TOP: f32 = 38.;
/// Checks listed before the rest fold into "+N more".
const CARD_CHECKS: usize = 5;

impl SessionView {
    /// The tab was opened by an agent prompt about a GitHub issue (the
    /// Issues pane's): its card follows that issue.
    pub(crate) fn set_opened_from_issue(&mut self, issue: Option<u64>) {
        self.git.work.opened_from_issue = issue;
    }

    /// The issue this tab follows: the one it was opened from, else the first
    /// its branch names.
    fn tab_issue(&self) -> Option<u64> {
        pull_request::tab_issue(self.git.work.opened_from_issue, self.tab_branch())
    }

    fn tab_branch(&self) -> Option<&str> {
        self.git.snapshot.as_ref().and_then(|s| s.branch.as_deref())
    }

    /// Read the card's issue, pull request and commits once per branch and
    /// issue: another branch (or issue) starts from nothing and reads again.
    fn ensure_work(&mut self, cx: &mut Context<Self>) {
        if self.is_remote() {
            return;
        }
        let (Some(issue), Some(branch)) = (self.tab_issue(), self.tab_branch()) else {
            return;
        };
        let key = (branch.to_string(), issue);
        if self.git.work.read_for.as_ref() == Some(&key) {
            return;
        }
        let work = &mut self.git.work;
        work.issue = None;
        work.pull_request = None;
        work.commits_ahead = 0;
        work.read_for = Some(key);
        self.read_work(cx);
    }

    /// Read again at turn end: the agent may have committed, pushed or
    /// opened the pull request since.
    pub(in crate::features::session) fn refresh_work(&mut self, cx: &mut Context<Self>) {
        if self.git.work.read_for.is_some() {
            self.read_work(cx);
        }
    }

    fn read_work(&mut self, cx: &mut Context<Self>) {
        let Some((branch, number)) = self.git.work.read_for.clone() else {
            return;
        };
        self.git.work.seq += 1;
        let seq = self.git.work.seq;
        let cwd = self.cwd.clone();
        cx.spawn(async move |this, cx| {
            let (issue, pull_request, ahead) = cx
                .background_executor()
                .spawn(async move {
                    let issue = git::gh::issue(&cwd, number);
                    let pull_request = git::gh::pull_request(&cwd, &branch);
                    let ahead = match pull_request {
                        Some(_) => 0,
                        None => git::commits_ahead(&cwd),
                    };
                    (issue, pull_request, ahead)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let work = &mut this.git.work;
                if work.seq != seq {
                    return;
                }
                // A failed issue read keeps the title the card already shows.
                work.issue = issue.or(work.issue.take());
                work.pull_request = pull_request;
                work.commits_ahead = ahead;
                this.poll_work(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// While the pull request's checks are pending, read it again every
    /// [`POLL`]; one timer at a time, none once the checks settle.
    fn poll_work(&mut self, cx: &mut Context<Self>) {
        let polls = self
            .git
            .work
            .pull_request
            .as_ref()
            .is_some_and(pull_request::polls);
        if !polls || self.git.work.polling {
            return;
        }
        self.git.work.polling = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POLL).await;
            let _ = this.update(cx, |this, cx| {
                this.git.work.polling = false;
                if this
                    .git
                    .work
                    .pull_request
                    .as_ref()
                    .is_some_and(pull_request::polls)
                {
                    this.read_work(cx);
                }
            });
        })
        .detach();
    }

    fn toggle_work_card(&mut self, cx: &mut Context<Self>) {
        self.git.work.open = !self.git.work.open;
        cx.notify();
    }

    /// The card folded: the issue, its pull request and the CI summary as
    /// chips above the conversation. A click unfolds the card.
    pub(super) fn render_tab_chips(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.ensure_work(cx);
        let issue = self.tab_issue();
        let work = &self.git.work;
        let pr = work.pull_request.as_ref();
        if issue.is_none() && pr.is_none() {
            return None;
        }
        let open = work.open;
        let issue_tone = issue_tone(work.issue.as_ref());
        let ci = pr
            .map(|pr| Checks::of(&pr.checks))
            .filter(|c| c.total() > 0);
        let key = if open {
            "issues.card.hide"
        } else {
            "issues.card.show"
        };
        let toggle = h_flex()
            .id("work-card-toggle")
            .debug_selector(|| "work-card-toggle".into())
            .gap_1p5()
            .p_0p5()
            .rounded_md()
            .cursor_pointer()
            .hover(|d| d.bg(ui::surface_hover()))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_work_card(cx)))
            .tooltip(move |window, cx| Tooltip::new(language::text(cx, key)).build(window, cx))
            .when_some(issue, |d, number| {
                d.child(chip(IconName::CircleDot, format!("#{number}"), issue_tone))
            })
            .when_some(pr, |d, pr| {
                let text = format!(
                    "{}{}",
                    language::text(cx, "issues.tab.pull_request"),
                    pr.number
                );
                d.child(chip(IconName::GitCompare, text, pr_tone(pr)))
            })
            .when_some(ci, |d, ci| {
                let (icon, tone) = ci_look(&ci);
                let text = format!(
                    "{} {}/{}",
                    language::text(cx, "issues.card.ci"),
                    ci.passed,
                    ci.total()
                );
                d.child(chip(icon, text, tone))
            })
            .child(
                Icon::new(if open {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .xsmall()
                .text_color(ui::faint()),
            );
        Some(
            h_flex()
                .flex_none()
                .w_full()
                .px_3()
                .pt_2()
                .child(toggle)
                .into_any_element(),
        )
    }

    /// The card unfolded: where the issue's work stands, stage by stage, with
    /// the pull request's checks once there is one.
    pub(super) fn render_work_card(
        &self,
        rem_size: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let work = &self.git.work;
        if !work.open {
            return None;
        }
        let number = self.tab_issue()?;
        let branch = self.tab_branch().map(str::to_string);
        let pr = work.pull_request.as_ref();
        let track = Track {
            issue: Some(number),
            branch: branch.as_deref(),
            commits_ahead: work.commits_ahead,
            pull_request: pr,
        };
        let stages = pull_request::stages(&track);
        let pane = self.pane_width.get() / f32::from(rems(1. / 16.).to_pixels(rem_size));
        let w = (pane - 24.).clamp(220., CARD_W);
        let issue_url = work.issue.as_ref().map(|issue| issue.url.clone());
        let title = pr
            .map(|pr| pr.title.clone())
            .or_else(|| work.issue.as_ref().map(|issue| issue.title.clone()))
            .unwrap_or_default();

        let header = h_flex()
            .gap_2()
            .items_start()
            .child(badge(pr, work.issue.as_ref()))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(rems(10.5 / 16.))
                            .text_color(ui::muted())
                            .child(headline(number, pr, cx)),
                    )
                    .child(
                        div()
                            .text_size(rems(12.5 / 16.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui::fg())
                            .line_clamp(2)
                            .child(title),
                    ),
            )
            .child(
                ActionButton::new("work-card-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "issues.card.hide"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_work_card(cx))),
            );

        let body = match pr {
            None => v_flex().gap_2().child(
                div()
                    .text_size(rems(11. / 16.))
                    .text_color(ui::muted())
                    .child(
                        language::text(cx, "issues.card.no_pr").replace("{n}", &number.to_string()),
                    ),
            ),
            Some(pr) => v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .gap_1p5()
                        .flex_wrap()
                        .when(pr.closing_issues.contains(&number), |d| {
                            let text = language::text(cx, "issues.card.closes")
                                .replace("{n}", &number.to_string());
                            d.child(chip(
                                IconName::CircleDot,
                                text,
                                issue_tone(work.issue.as_ref()),
                            ))
                        })
                        .child(
                            chip(
                                IconName::GitBranch,
                                format!("{} → {}", pr.head, pr.base),
                                ui::muted(),
                            )
                            .min_w_0(),
                        ),
                )
                .child(self.render_checks(pr, cx)),
        };

        let mut actions = h_flex().gap_1p5().flex_wrap();
        match pr {
            None => {
                let prompt_branch = branch.clone().unwrap_or_default();
                actions = actions.child(
                    ActionButton::new("work-card-create-pr")
                        .debug_selector(|| "work-card-create-pr".into())
                        .primary()
                        .xsmall()
                        .icon(Icon::new(IconName::GitCompare))
                        .label(language::text(cx, "issues.card.create_pr"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let prompt = pull_request::create_pr_prompt(number, &prompt_branch);
                            this.send_prompt(prompt, cx);
                        })),
                );
                if let Some(url) = issue_url {
                    actions = actions.child(link_button(
                        "work-card-view-issue",
                        IconName::ExternalLink,
                        language::text(cx, "issues.card.view_issue"),
                        url,
                    ));
                }
            }
            Some(pr) => {
                actions = actions
                    .child(link_button(
                        "work-card-open-pr",
                        IconName::ExternalLink,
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

        Some(
            v_flex()
                .id("work-card")
                .debug_selector(|| "work-card".into())
                .absolute()
                .top(rems(CARD_TOP / 16.))
                .left(rems(12. / 16.))
                .w(rems(w / 16.))
                .p_3()
                .gap_3()
                .rounded(rems(14. / 16.))
                .bg(ui::popover_bg())
                .border_1()
                .border_color(ui::border_strong().opacity(0.8))
                .occlude()
                .shadow(vec![BoxShadow {
                    color: ui::backdrop().opacity(0.34),
                    offset: point(px(0.), px(10.)),
                    blur_radius: px(30.),
                    spread_radius: px(2.),
                    inset: false,
                }])
                .child(header)
                .child(render_stages(&stages, cx))
                .child(body)
                .child(actions)
                .into_any_element(),
        )
    }

    fn render_checks(&self, pr: &PullRequest, cx: &App) -> AnyElement {
        if pr.checks.is_empty() {
            return div()
                .text_size(rems(11. / 16.))
                .text_color(ui::faint())
                .child(language::text(cx, "issues.card.no_checks"))
                .into_any_element();
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        // Failed and running checks first: they are what needs a look.
        let mut checks: Vec<&Check> = pr.checks.iter().collect();
        checks.sort_by_key(|check| check_rank(check.state));
        let hidden = checks.len().saturating_sub(CARD_CHECKS);
        v_flex()
            .gap_1()
            .children(checks.into_iter().take(CARD_CHECKS).map(|check| {
                let (icon, tone) = check_look(check.state);
                h_flex()
                    .gap_2()
                    .child(Icon::new(icon).xsmall().text_color(tone))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(11. / 16.))
                            .text_color(ui::fg())
                            .child(check.name.clone()),
                    )
                    .when_some(pull_request::check_duration_ms(check, now_ms), |d, ms| {
                        d.child(
                            div()
                                .flex_none()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(10.))
                                .text_color(ui::faint())
                                .child(ui::format_duration(ms)),
                        )
                    })
            }))
            .when(hidden > 0, |d| {
                d.child(
                    div()
                        .text_size(rems(10.5 / 16.))
                        .text_color(ui::faint())
                        .child(
                            language::text(cx, "issues.card.more")
                                .replace("{n}", &hidden.to_string()),
                        ),
                )
            })
            .into_any_element()
    }
}

/// The stages in a row, each a dot over its name, joined by lines that fill
/// in as the work moves along.
fn render_stages(stages: &[(Stage, Status)], cx: &App) -> AnyElement {
    let mut row = h_flex().w_full().items_start();
    for (index, &(stage, status)) in stages.iter().enumerate() {
        if index > 0 {
            let done = status != Status::Waiting;
            row = row.child(div().flex_1().h(px(1.5)).mt(rems(4. / 16.)).bg(if done {
                ui::success()
            } else {
                ui::border()
            }));
        }
        let tone = status_tone(status);
        row = row.child(
            v_flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .size(rems(9. / 16.))
                        .rounded_full()
                        .when(status == Status::Waiting, |d| {
                            d.border_1().border_color(ui::border_strong())
                        })
                        .when(status != Status::Waiting, |d| d.bg(tone))
                        .when(status == Status::Active, |d| {
                            d.border_2().border_color(tone.opacity(0.35))
                        }),
                )
                .child(
                    div()
                        .text_size(rems(9.5 / 16.))
                        .text_color(if status == Status::Waiting {
                            ui::faint()
                        } else {
                            ui::muted()
                        })
                        .child(language::text(cx, stage_key(stage))),
                ),
        );
    }
    row.into_any_element()
}

/// A pill with an icon: the card's chips.
fn chip(icon: IconName, text: impl Into<SharedString>, tone: Hsla) -> Div {
    h_flex()
        .flex_shrink_0()
        .gap_1()
        .px_1p5()
        .py(px(1.))
        .rounded_md()
        .text_size(rems(10.5 / 16.))
        .text_color(tone)
        .bg(tone.opacity(0.12))
        .border_1()
        .border_color(tone.opacity(0.22))
        .child(Icon::new(icon).xsmall())
        .child(div().truncate().child(text.into()))
}

fn link_button(id: &'static str, icon: IconName, label: String, url: String) -> ActionButton {
    ActionButton::new(id)
        .debug_selector(move || id.to_string())
        .outline()
        .xsmall()
        .icon(Icon::new(icon))
        .label(label)
        .on_click(move |_, _, cx| cx.open_url(&url))
}

/// The card's leading icon: the pull request's when there is one.
fn badge(pr: Option<&PullRequest>, issue: Option<&Issue>) -> Div {
    let (icon, tone) = match pr {
        Some(pr) => (IconName::GitCompare, pr_tone(pr)),
        None => (IconName::CircleDot, issue_tone(issue)),
    };
    div()
        .size(rems(24. / 16.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(7. / 16.))
        .bg(tone.opacity(0.14))
        .child(Icon::new(icon).xsmall().text_color(tone))
}

/// "Issue #199 · open" or "PR #202 · draft", above the title.
fn headline(number: u64, pr: Option<&PullRequest>, cx: &App) -> String {
    match pr {
        None => format!("{} #{number}", language::text(cx, "issues.card.issue")),
        Some(pr) => {
            let state = match (pr.state, pr.draft) {
                (pull_request::State::Merged, _) => "issues.card.state.merged",
                (pull_request::State::Closed, _) => "issues.card.state.closed",
                (_, true) => "issues.card.state.draft",
                _ => "issues.card.state.open",
            };
            format!(
                "{}{} · {}",
                language::text(cx, "issues.tab.pull_request"),
                pr.number,
                language::text(cx, state)
            )
        }
    }
}

fn issue_tone(issue: Option<&Issue>) -> Hsla {
    match issue.map(|issue| issue.state) {
        Some(issues::State::Open) => ui::success(),
        Some(issues::State::Closed) => ui::purple(),
        None => ui::muted(),
    }
}

fn pr_tone(pr: &PullRequest) -> Hsla {
    match (pr.state, pr.draft) {
        (pull_request::State::Merged, _) => ui::purple(),
        (pull_request::State::Closed, _) => ui::danger(),
        (_, true) => ui::muted(),
        _ => ui::accent(),
    }
}

fn ci_look(ci: &Checks) -> (IconName, Hsla) {
    if ci.failed > 0 {
        (IconName::CircleX, ui::danger())
    } else if ci.waiting > 0 {
        (IconName::LoaderCircle, ui::warning())
    } else {
        (IconName::CircleCheck, ui::success())
    }
}

fn check_look(state: CheckState) -> (IconName, Hsla) {
    match state {
        CheckState::Passed => (IconName::CircleCheck, ui::success()),
        CheckState::Failed => (IconName::CircleX, ui::danger()),
        CheckState::Running => (IconName::LoaderCircle, ui::warning()),
        CheckState::Pending => (IconName::Circle, ui::faint()),
        CheckState::Skipped => (IconName::CircleSlash, ui::faint()),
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

fn status_tone(status: Status) -> Hsla {
    match status {
        Status::Done => ui::success(),
        Status::Active => ui::accent(),
        Status::Failed => ui::danger(),
        Status::Waiting => ui::faint(),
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
