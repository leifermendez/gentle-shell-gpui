//! A plan has a known number of steps. Without one, the strip is a history
//! of recent events, never a prediction of how much work is left.

mod factory;

use gentle_core::git::issues::Mention;
use std::borrow::Cow;

use gentle_core::run_panel::workflow::{self, Phase};
use gentle_core::run_panel::{self, RunActivity};
use gentle_core::todo_view::{self, Progress};
use gentle_core::transcript::{
    Item, ToolStatus, format_tokens,
    lanes::{Role, Step},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{SessionView, clock, todo_styles};
use crate::shared::{
    language::text,
    panel_borders,
    ui::{self, ScrollArea as _},
};

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Done,
    Current,
    Next,
    Recorded,
    Pending,
    Blocked,
    Dropped,
    Failed,
}

enum RowLabel {
    Text(String, Option<String>),
    Badge(SharedString),
}

fn activity_chip(name: SharedString, failed: bool) -> Div {
    ui::chip(name, if failed { ui::danger() } else { ui::accent() })
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
}

impl Mark {
    fn task(status: &str) -> Self {
        match status {
            "done" => Self::Done,
            "in_progress" => Self::Current,
            "blocked" => Self::Blocked,
            "dropped" => Self::Dropped,
            _ => Self::Pending,
        }
    }

    fn event(status: ToolStatus) -> Self {
        match status {
            ToolStatus::Done => Self::Done,
            ToolStatus::Running => Self::Current,
            ToolStatus::Failed => Self::Failed,
        }
    }

    fn color(self) -> Hsla {
        match self {
            Self::Done => ui::success(),
            Self::Current | Self::Next => ui::info(),
            Self::Recorded => ui::muted(),
            Self::Pending => ui::border(),
            Self::Blocked => ui::warning(),
            Self::Dropped => ui::faint(),
            Self::Failed => ui::danger(),
        }
    }
}

fn figure(value: String) -> Div {
    div()
        .flex_none()
        .font_family(ui::mono())
        .text_size(ui::code_rems(11.))
        .text_color(ui::muted())
        .child(value)
}

impl SessionView {
    pub(super) fn run_activity(&self) -> RunActivity<'_> {
        let items = &self.transcript.items;
        // The prompt can precede its user echo. Don't attribute the previous
        // turn's calls to it while the backend is still picking it up.
        if let Some(pending) = &self.live.pending
            && pending.idle
            && pending.base == items.len()
        {
            return run_panel::activity(&[]);
        }
        let mut activity = run_panel::activity(items);
        for step in &mut activity.recent {
            if step.status == ToolStatus::Done
                && self
                    .list
                    .activity_badge(step.index)
                    .is_some_and(|badge| badge.failed)
            {
                step.status = ToolStatus::Failed;
            }
        }
        activity
    }

    /// The steps to show: a report's (with those still to come when its lane
    /// is unknown) or, for an issue conversation with no report, the ones
    /// every lane shares. Never a run, so a chat without an issue has none.
    fn factory_steps(&self) -> Option<Cow<'_, [Phase]>> {
        match self.list.workflow() {
            Some(run) => Some(run.upcoming()),
            None if self.names_issue() => Some(Cow::Owned(workflow::planned())),
            None => None,
        }
    }

    fn names_issue(&self) -> bool {
        matches!(self.git.work.record.current(), Some(Mention::Issue(_)))
    }

    /// `steps` come from [`Self::factory_steps`], computed once per draw.
    fn run_strip(
        &self,
        activity: &RunActivity<'_>,
        steps: Option<&[Phase]>,
        mini: bool,
    ) -> Option<Div> {
        let tasks = &self.todo.tasks;
        let workflow = self.list.workflow();
        // Tasks keep the header of an issue conversation, as in any other.
        let steps = steps.filter(|_| workflow.is_some() || tasks.is_empty());
        if steps.is_none() && tasks.len() > 32 {
            return Some(
                todo_styles::progress_bar(Progress::of(tasks))
                    .when(mini, |bar| bar.max_w(relative(0.45))),
            );
        }
        let marks: Vec<_> = if let Some(phases) = steps {
            phases
                .iter()
                .map(|phase| factory::mark(phase.status))
                .collect()
        } else if tasks.is_empty() {
            activity
                .recent
                .iter()
                .map(|s| Mark::event(s.status))
                .collect()
        } else {
            tasks.iter().map(|t| Mark::task(&t.status)).collect()
        };
        if marks.is_empty() {
            return None;
        }
        let width = |mark: Mark| {
            if mini && matches!(mark, Mark::Current | Mark::Next) {
                22.
            } else {
                14.
            }
        };
        let total = marks.iter().map(|&m| width(m) + 3.).sum::<f32>() - 3.;
        Some(
            h_flex()
                .w_full()
                .min_w_0()
                .gap(rems(3. / 16.))
                .overflow_hidden()
                .when(mini, |d| d.w(rems(total / 16.)).max_w(relative(0.45)))
                .children(marks.into_iter().map(|mark| {
                    div()
                        .flex_1()
                        .flex_grow(width(mark))
                        .h(rems(4. / 16.))
                        .rounded_full()
                        .bg(mark.color())
                })),
        )
    }

    fn run_caption(&self, activity: &RunActivity<'_>, cx: &App) -> String {
        if let Some(run) = self.list.workflow() {
            return factory::caption(run, cx);
        }
        let tasks = &self.todo.tasks;
        if tasks.is_empty() && self.names_issue() {
            return text(cx, "factory.title");
        }
        if let Some(at) = tasks.iter().position(|task| task.status == "in_progress") {
            return format!(
                "{} {} {} {}",
                text(cx, "session.run.step"),
                at + 1,
                text(cx, "session.view.of"),
                tasks.len()
            );
        }
        if !tasks.is_empty() {
            return format!(
                "{} · {}",
                text(cx, "session.todo.panel_tasks"),
                Progress::of(tasks).label()
            );
        }
        if activity.recent.is_empty() {
            return text(
                cx,
                if self.busy() {
                    "session.todo.board_working"
                } else {
                    "session.run.empty"
                },
            );
        }
        text(cx, "session.run.recent")
    }

    pub(super) fn run_progress(&self, activity: &RunActivity<'_>, cx: &mut Context<Self>) -> Div {
        let steps = self.factory_steps();
        if let Some(run) = self.list.workflow() {
            let (state, color) = factory::state(run, cx);
            let caption = factory::caption(run, cx);
            let tooltip = format!("{} · {} · {state} · {caption}", run.issue, run.run_id);
            return h_flex()
                .debug_selector(|| "factory-progress".into())
                .w_full()
                .min_w_0()
                .gap_2()
                .text_xs()
                .children(self.run_strip(activity, steps.as_deref(), true))
                .child(
                    div()
                        .id("run-progress-current")
                        .min_w_0()
                        .truncate()
                        .text_color(ui::fg())
                        .child(caption)
                        .tooltip(move |window, cx| ui::tooltip(tooltip.clone()).build(window, cx)),
                )
                .child(
                    ui::chip(state, color)
                        .min_w_0()
                        .max_w(relative(0.4))
                        .truncate(),
                );
        }
        let current = todo_view::current(&self.todo.tasks)
            .map(|task| task.title.as_str())
            .or_else(|| {
                self.desktop
                    .sections()
                    .phase_label()
                    .filter(|_| self.busy())
            });
        let badge = activity
            .recent
            .last()
            .filter(|_| current.is_none())
            .and_then(|step| {
                let RowLabel::Badge(name) = self.run_event(step, cx) else {
                    return None;
                };
                Some((name, step.status == ToolStatus::Failed))
            });
        h_flex()
            .w_full()
            .min_w_0()
            .gap(rems(10. / 16.))
            .text_xs()
            .text_color(ui::muted())
            .children(self.run_strip(activity, steps.as_deref(), true))
            .when_some(badge, |row, (name, failed)| {
                row.child(
                    activity_chip(name.clone(), failed)
                        .id("run-progress-current")
                        .tooltip(move |window, cx| ui::tooltip(name.clone()).build(window, cx)),
                )
            })
            .when_some(current, |row, title| {
                let title = SharedString::from(title.to_owned());
                row.child(
                    div()
                        .id("run-progress-current")
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ui::fg())
                        .child(title.clone())
                        .tooltip(move |window, cx| ui::tooltip(title.clone()).build(window, cx)),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(self.run_caption(activity, cx)),
            )
            .when_some(self.turn_since().filter(|_| self.busy()), |d, since| {
                d.child(figure(clock(since.elapsed())))
            })
    }

    pub(super) fn run_panel(
        &self,
        activity: &RunActivity<'_>,
        work_card: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let tasks = &self.todo.tasks;
        let workflow = self.list.workflow();
        let steps = self.factory_steps();
        let lead = steps
            .as_ref()
            .filter(|_| workflow.is_none())
            .map_or(0, |s| s.len());
        let badge = if self.needs_you() || self.desktop.sections().question_pending() {
            ui::chip(text(cx, "session.run.waiting"), ui::warning())
        } else if let Some(run) = workflow {
            let (state, color) = factory::state(run, cx);
            ui::chip(state, color)
        } else if self.busy() || self.is_running_shell() {
            ui::chip(text(cx, "session.todo.board_working"), ui::blue_on()).bg(ui::blue_bg())
        } else if tasks.iter().any(|task| task.status == "blocked") {
            ui::chip(text(cx, "session.run.blocked"), ui::warning())
        } else {
            ui::chip(text(cx, "session.run.idle"), ui::muted())
        };
        let title = if let Some(run) = workflow {
            format!(
                "{} #{}",
                text(cx, "factory.title"),
                run.issue.rsplit('#').next().unwrap_or_default()
            )
        } else {
            let label = text(cx, "session.run.title");
            match self.git.work.record.current() {
                Some(Mention::Issue(n) | Mention::PullRequest(n)) => format!("{label} #{n}"),
                None => label,
            }
        };
        let header = v_flex()
            .flex_none()
            .border_b_1()
            .border_color(ui::border())
            .px_4()
            .pt(rems(14. / 16.))
            .pb(rems(10. / 16.))
            .gap_1p5()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .id("run-panel-title")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(15. / 16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui::fg())
                            .child(title.clone())
                            .tooltip(move |window, cx| {
                                ui::tooltip(title.clone()).build(window, cx)
                            }),
                    )
                    .child(badge.flex_none()),
            )
            .children(self.run_strip(activity, steps.as_deref(), false))
            .child(
                h_flex()
                    .justify_between()
                    .text_xs()
                    .text_color(ui::muted())
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(self.run_caption(activity, cx)),
                    )
                    .when_some(workflow.and_then(|run| run.lane), |row, lane| {
                        row.child(div().flex_none().child(factory::lane_label(lane, cx)))
                    })
                    .when_some(
                        self.turn_since()
                            .filter(|_| workflow.is_none() && self.busy()),
                        |row, since| {
                            row.child(figure(clock(since.elapsed())))
                                .child(ui::each_second())
                        },
                    ),
            );
        let mut timeline = v_flex().w_full().flex_none();
        if let (Some(run), Some(phases)) = (workflow, &steps) {
            timeline = self.factory_timeline(timeline, phases, Some(run), cx);
        } else {
            if let Some(phases) = &steps {
                if !tasks.is_empty() {
                    timeline = timeline.child(heading(text(cx, "factory.title")));
                }
                timeline = self.factory_timeline(timeline, phases, None, cx);
            }
            if !tasks.is_empty() {
                timeline = timeline.child(heading(text(cx, "session.todo.panel_tasks")));
            }
            for (i, task) in tasks.iter().enumerate() {
                let i = lead + i;
                let mark = Mark::task(&task.status);
                let side = match mark {
                    Mark::Blocked => Some(text(cx, "session.run.blocked")),
                    Mark::Dropped => Some(text(cx, "session.run.dropped")),
                    _ => None,
                };
                timeline = timeline.child(self.run_row(
                    i,
                    lead..lead + tasks.len(),
                    mark,
                    RowLabel::Text(task.title.clone(), task.note.clone()),
                    side,
                ));
            }
        }
        if !activity.recent.is_empty() {
            let offset = workflow.map_or(lead + tasks.len(), |_| {
                steps.as_ref().map_or(0, |s| s.len())
            });
            timeline = timeline.child(heading(text(cx, "session.run.recent")));
            for (i, step) in activity.recent.iter().enumerate() {
                let label = self.run_event(step, cx);
                let elapsed = self
                    .tool_duration(step.index, step.status, step.duration_ms)
                    .map(|d| ui::format_duration(d.as_millis() as u64));
                timeline = timeline.child(self.run_row(
                    offset + i,
                    offset..offset + activity.recent.len(),
                    Mark::event(step.status),
                    label,
                    elapsed,
                ));
            }
        }
        let body = v_flex()
            .w_full()
            .gap(rems(14. / 16.))
            .px_4()
            .pt_3()
            .pb_4()
            .child(timeline)
            .children(workflow.and_then(|run| factory::metrics(run, cx)))
            .children(self.run_links(cx))
            .when(activity.calls > 0, |d| {
                d.child(meter(
                    text(cx, "session.details.tool_calls"),
                    activity.calls.to_string(),
                    None,
                ))
            })
            .children(self.run_tokens(cx))
            .children(work_card);
        v_flex()
            .debug_selector(|| "run-panel".into())
            .flex_none()
            .w(rems(gentle_core::chat_width::RUN_WIDTH / 16.))
            .h_full()
            .min_h_0()
            .border_l_1()
            .border_color(panel_borders::edge(cx))
            .bg(ui::surface())
            .child(header)
            .child(
                div()
                    .id("run-body")
                    .flex_1()
                    .min_h_0()
                    .scroll_y()
                    .child(body),
            )
    }

    fn run_event(&self, step: &Step<'_>, cx: &App) -> RowLabel {
        if let Role::Helper(agent) = step.role {
            return RowLabel::Badge(agent.to_owned().into());
        }
        if let Some(badge) = self.list.activity_badge(step.index) {
            return RowLabel::Badge(badge.label.clone());
        }
        if matches!(self.transcript.items[step.index], Item::User { .. }) {
            let prompt = self.list.marks().last().filter(|p| p.index == step.index);
            if let Some(skill) = prompt.filter(|p| p.skill) {
                return RowLabel::Badge(skill.label.clone());
            }
            return RowLabel::Text(
                text(cx, "session.lanes.you"),
                prompt.map(|p| p.label.to_string()),
            );
        }
        RowLabel::Badge(
            text(
                cx,
                if step.role == Role::Assistant {
                    "session.agents.column.agent"
                } else {
                    "session.lanes.system"
                },
            )
            .into(),
        )
    }

    fn run_row(
        &self,
        index: usize,
        group: std::ops::Range<usize>,
        mark: Mark,
        caption: RowLabel,
        side: Option<String>,
    ) -> Stateful<Div> {
        let active = matches!(mark, Mark::Current | Mark::Next);
        let (label, line, detail) = match caption {
            RowLabel::Badge(name) => {
                let badge = activity_chip(name.clone(), mark == Mark::Failed).debug_selector({
                    let name = name.clone();
                    move || format!("run-badge-{name}")
                });
                (name, h_flex().flex_1().min_w_0().child(badge), None)
            }
            RowLabel::Text(title, detail) => {
                let detail = detail.filter(|s| !s.trim().is_empty());
                let label = SharedString::from(
                    detail
                        .as_ref()
                        .map_or_else(|| title.clone(), |s| format!("{title} · {s}")),
                );
                let line = div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(match mark {
                        Mark::Done => ui::fg(),
                        Mark::Current | Mark::Next => ui::blue_on(),
                        Mark::Failed | Mark::Blocked => mark.color(),
                        _ => ui::muted(),
                    })
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(if active { title.into() } else { label.clone() });
                (label, line, detail)
            }
        };
        let mut marker = h_flex()
            .relative()
            .size(rems(18. / 16.))
            .justify_center()
            .bg(ui::surface());
        marker = match mark {
            Mark::Current => marker.child(self.live_slots.slot(("run-current", index), || {
                ui::ring_spinner(ui::info(), rems(1.)).into_any_element()
            })),
            Mark::Failed => marker.child(ui::factory_icon("error", 16., mark.color())),
            Mark::Blocked => marker.child(ui::factory_icon("pause", 16., mark.color())),
            Mark::Dropped => {
                marker.child(Icon::new(IconName::Ban).small().text_color(mark.color()))
            }
            _ => marker.bg(transparent_black()).child(
                div()
                    .size(rems(10. / 16.))
                    .rounded_full()
                    .bg(mark.color())
                    .when(mark == Mark::Pending, |d| {
                        d.bg(ui::surface())
                            .border_2()
                            .border_color(ui::border_strong())
                    }),
            ),
        };
        let rail = v_flex()
            .relative()
            .flex_none()
            .w(rems(18. / 16.))
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .w(px(2.))
                    .top(if index == group.start {
                        relative(0.5)
                    } else {
                        relative(0.)
                    })
                    .bottom(if index + 1 == group.end {
                        relative(0.5)
                    } else {
                        relative(0.)
                    })
                    .bg(if mark == Mark::Done {
                        ui::success()
                    } else {
                        ui::border()
                    }),
            )
            .child(marker);
        let content = v_flex()
            .flex_1()
            .min_w_0()
            .justify_center()
            .gap_1p5()
            .when(active, |d| {
                d.my_1().p(rems(10. / 16.)).rounded_lg().bg(ui::blue_bg())
            })
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .child(line)
                    .children(side.map(figure)),
            )
            .when(active, |d| {
                d.children(detail.map(|s| {
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(ui::blue_on())
                        .child(s)
                }))
            });
        h_flex()
            .id(("run-row", index))
            .when(mark == Mark::Next, |row| {
                row.debug_selector(move || format!("factory-next-{index}"))
            })
            .when(mark == Mark::Failed, |row| {
                row.debug_selector(move || format!("run-error-{index}"))
            })
            .items_stretch()
            .min_h(rems(28. / 16.))
            .gap(rems(10. / 16.))
            .text_size(rems(13. / 16.))
            .child(rail)
            .child(content)
            .tooltip(move |window, cx| ui::tooltip(label.clone()).build(window, cx))
    }

    fn run_links(&self, cx: &App) -> Option<Div> {
        let work = &self.git.work;
        let branch = self
            .git
            .snapshot
            .as_ref()
            .and_then(|git| git.branch.as_deref());
        let current = work.read_for.as_ref().is_some_and(|(at, subject)| {
            branch == Some(at.as_str()) && work.record.current() == Some(*subject)
        });
        let repo = work
            .repo
            .as_ref()
            .and_then(Option::as_ref)
            .map(|(owner, name)| format!("{owner}/{name}"))
            .or_else(|| self.git.repository.clone());
        let folder = match &self.remote {
            Some(at) => crate::features::remote::session_cwd(at, cx),
            None => Some(self.cwd.clone()),
        };
        let mut links = Vec::new();
        let mut add = |icon: Icon, key: &'static str, value: String, url: Option<String>| {
            links.push(
                h_flex()
                    .id(key)
                    .gap_2()
                    .text_size(rems(13. / 16.))
                    .text_color(ui::muted())
                    .child(icon)
                    .child(text(cx, key))
                    .child(div().flex_1().min_w_0())
                    .child(
                        div()
                            .max_w(rems(190. / 16.))
                            .min_w_0()
                            .truncate()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(12.))
                            .text_color(ui::fg())
                            .child(value.clone()),
                    )
                    .tooltip(move |window, cx| ui::tooltip(value.clone()).build(window, cx))
                    .when_some(url.filter(|u| u.starts_with("https://")), |d, url| {
                        d.cursor_pointer()
                            .hover(|d| d.bg(ui::surface_hover()))
                            .on_click(move |_, _, cx| cx.open_url(&url))
                    }),
            );
        };
        let workflow = self.list.workflow();
        if let Some(run) = workflow {
            add(
                ui::factory_icon("dot", 14., ui::success()),
                "issues.card.issue",
                run.issue.clone(),
                factory::link(&run.issue, "issues"),
            );
            add(
                Icon::new(IconName::FolderGit).xsmall(),
                "session.run.title",
                run.run_id.clone(),
                None,
            );
            if let Some(pr) = &run.pr {
                add(
                    ui::factory_icon("pr", 14., ui::info()),
                    "issues.card.pr",
                    pr.clone(),
                    factory::link(pr, "pull"),
                );
            }
        } else if current && let Some(issue) = &work.issue {
            add(
                ui::factory_icon("dot", 14., ui::success()),
                "issues.card.issue",
                format!("#{}", issue.number),
                Some(issue.url.clone()),
            );
        }
        if let Some(repo) = repo.filter(|_| workflow.is_none()) {
            add(
                Icon::new(IconName::FolderGit).xsmall(),
                "session.run.repository",
                repo,
                None,
            );
        }
        if let Some(branch) = workflow.map_or(branch, |run| run.branch.as_deref()) {
            add(
                ui::factory_icon("branch", 14., ui::muted()),
                "history.card.branch",
                branch.to_owned(),
                None,
            );
        }
        if let Some(tree) = workflow.and_then(|run| run.worktree.as_ref()) {
            add(
                ui::factory_icon("folder", 14., ui::muted()),
                "factory.worktree",
                tree.clone(),
                None,
            );
        } else if let Some(path) = folder.filter(|_| workflow.is_none()) {
            add(
                ui::factory_icon("folder", 14., ui::muted()),
                "session.details.project",
                path.display().to_string(),
                None,
            );
        }
        if workflow.is_none()
            && current
            && let Some(pr) = &work.pull_request
        {
            add(
                ui::factory_icon("pr", 14., ui::info()),
                "issues.card.pr",
                format!("#{}", pr.number),
                Some(pr.url.clone()),
            );
        }
        if let Some(model) = &self.models.current {
            add(
                Icon::new(IconName::Bot).xsmall(),
                "session.details.model",
                model.name.clone(),
                None,
            );
        }
        (!links.is_empty()).then(|| {
            v_flex()
                .gap_1p5()
                .flex_none()
                .child(ui::section_label(text(cx, "session.run.links")))
                .children(links)
        })
    }

    fn run_tokens(&self, cx: &App) -> Option<Div> {
        let window = self.context_window().filter(|&w| w > 0);
        let used = self.usage.context_tokens;
        let percent = self.usage.context_percent;
        let mut value = match (used, window) {
            (Some(n), Some(w)) => format!("{} / {}", format_tokens(n), format_tokens(w)),
            (Some(n), None) => format_tokens(n),
            _ => format!("{:.0}%", percent?),
        };
        if self.usage.context_estimated {
            value.insert(0, '~');
        }
        let fraction = percent
            .map(|p| p as f32 / 100.)
            .or_else(|| used.zip(window).map(|(n, w)| n as f32 / w as f32));
        Some(meter(
            text(cx, "session.agents.usage.tokens"),
            value,
            fraction,
        ))
    }
}

fn heading(title: String) -> Div {
    ui::section_label(title)
        .pl(rems(28. / 16.))
        .pt_1p5()
        .min_h(rems(30. / 16.))
        .text_color(ui::fg())
        .text_size(rems(11. / 16.))
}

fn meter(label: String, value: String, fraction: Option<f32>) -> Div {
    h_flex()
        .gap_2()
        .text_xs()
        .text_color(ui::muted())
        .child(div().w(rems(90. / 16.)).child(label))
        .child(div().flex_1().min_w_0().when_some(fraction, |d, f| {
            d.h(rems(6. / 16.)).rounded_full().bg(ui::raised()).child(
                div()
                    .h_full()
                    .w(relative(f.clamp(0., 1.)))
                    .rounded_full()
                    .bg(ui::info()),
            )
        }))
        .child(figure(value).text_color(ui::fg()))
}
