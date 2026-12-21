//! Factory's phase timeline and the shared compact caption use one report.

use super::{Mark, RowLabel, SessionView, heading, meter, text, ui};
use gentle_core::run_panel::workflow::{Lane, Phase, State, Status, Workflow};
use gentle_core::transcript::format_tokens;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) fn mark(status: Status) -> Mark {
    match status {
        Status::Completed => Mark::Done,
        Status::Next => Mark::Next,
        Status::Pending => Mark::Pending,
        Status::Recorded => Mark::Recorded,
        Status::Waiting | Status::Blocked => Mark::Blocked,
        Status::Failed => Mark::Failed,
    }
}

pub(super) fn state(run: &Workflow, cx: &App) -> (String, Hsla) {
    let (key, color) = match run.state {
        State::Published => ("factory.state.published", ui::info()),
        State::Progress => ("bbc.report.progress", ui::info()),
        State::Paused => ("factory.state.paused", ui::muted()),
        State::Cleaned => ("factory.state.cleaned", ui::muted()),
        State::TargetReached => ("factory.state.target", ui::success()),
        State::AwaitingRunner => ("factory.state.runner", ui::warning()),
        State::AwaitingApproval => ("factory.state.approval", ui::warning()),
        State::AwaitingAudit => ("factory.state.audit", ui::warning()),
        State::AwaitingDeployment => ("factory.state.deployment", ui::warning()),
        State::AwaitingEvidence => ("factory.state.evidence", ui::warning()),
        State::BudgetExhausted => (
            run.budget_reason.unwrap_or("factory.state.budget"),
            ui::warning(),
        ),
        State::Blocked => ("session.run.blocked", ui::warning()),
        State::Failed => ("session.view.failed", ui::danger()),
        State::Done => ("factory.state.done", ui::success()),
        State::Reverted => ("factory.state.reverted", ui::danger()),
    };
    (text(cx, key), color)
}

pub(super) fn lane_label(lane: Lane, cx: &App) -> String {
    text(
        cx,
        match lane {
            Lane::Trivial => "factory.lane.trivial",
            Lane::Standard => "factory.lane.standard",
            Lane::HighRisk => "factory.lane.high_risk",
        },
    )
}

pub(super) fn caption(run: &Workflow, cx: &App) -> String {
    let Some(index) = run.focus else {
        return text(cx, "factory.title");
    };
    let phase = &run.phases[index];
    let mut title = text(cx, phase.label);
    if phase.status == Status::Next {
        title = format!("{}: {title}", text(cx, "factory.next"));
    }
    if run.lane.is_some() {
        format!("{}/{} · {title}", index + 1, run.phases.len())
    } else {
        title
    }
}

impl SessionView {
    /// `run` is absent while the conversation only names an issue: the steps
    /// are then pending, with no receipts, goal or link to a run.
    pub(super) fn factory_timeline(
        &self,
        mut timeline: Div,
        phases: &[Phase],
        run: Option<&Workflow>,
        cx: &App,
    ) -> Div {
        let mut start = 0;
        for group in phases.chunk_by(|a, b| a.group == b.group) {
            timeline = timeline.child(heading(text(cx, group[0].group)));
            for (i, phase) in group.iter().enumerate() {
                let side = match phase.status {
                    Status::Next => Some(text(cx, "factory.next")),
                    Status::Recorded => Some(text(cx, "bbc.report.recorded")),
                    Status::Waiting => Some(text(cx, "factory.waiting")),
                    Status::Blocked => Some(text(cx, "session.run.blocked")),
                    Status::Failed => Some(text(cx, "session.view.failed")),
                    _ if phase.id == "review" && phase.status == Status::Completed => {
                        Some(text(cx, "factory.review_passed"))
                    }
                    _ => phase.duration_ms.map(ui::format_duration),
                };
                let row = self.run_row(
                    start + i,
                    start..start + group.len(),
                    mark(phase.status),
                    RowLabel::Text(text(cx, phase.label), None),
                    side,
                );
                let index = start + i;
                timeline = timeline.child(row.when(phase.status == Status::Pending, |row| {
                    row.debug_selector(move || format!("factory-pending-{index}"))
                }));
                if let Some(proof) = phase.receipt
                    && let Some(issue) = run.and_then(|run| link(&run.issue, "issues"))
                {
                    let url = format!("{issue}#issuecomment-{}", proof.comment);
                    let mut label = text(cx, "factory.receipt")
                        .replace("{revision}", &proof.revision.to_string())
                        .replace("{count}", &proof.evidence.to_string());
                    if let Some(old) = proof.replaces {
                        label.push_str(
                            &text(cx, "factory.replaces").replace("{old}", &old.to_string()),
                        );
                    }
                    let tip = format!("{label}\n{url}");
                    timeline = timeline.child(
                        div()
                            .id(("factory-receipt", start + i))
                            .debug_selector(move || format!("factory-receipt-{}", proof.revision))
                            .ml(rems(28. / 16.))
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::blue_on())
                            .cursor_pointer()
                            .hover(|d| d.underline())
                            .child(label)
                            .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    );
                }
                if let Some((goal, _)) = run
                    .and_then(|run| run.goal)
                    .filter(|(_, id)| *id == phase.id)
                {
                    timeline = timeline.child(
                        div()
                            .debug_selector(|| "factory-goal".into())
                            .pl(rems(28. / 16.))
                            .text_xs()
                            .text_color(ui::blue_on())
                            .child(text(cx, "factory.stop").replace("{goal}", goal)),
                    );
                }
            }
            start += group.len();
        }
        timeline
    }
}

pub(super) fn metrics(run: &Workflow, cx: &App) -> Option<Div> {
    let rows = [
        ("factory.attempts", run.attempts.map(|n| n.to_string())),
        ("bbc.report.repairs", run.repairs.map(|n| n.to_string())),
        ("bbc.report.tokens", run.tokens.map(format_tokens)),
        ("factory.duration", run.duration_ms.map(ui::format_duration)),
    ];
    rows.iter().any(|(_, v)| v.is_some()).then(|| {
        v_flex()
            .gap_1p5()
            .flex_none()
            .child(ui::section_label(text(cx, "factory.metrics")))
            .children(
                rows.into_iter()
                    .filter_map(|(key, value)| Some(meter(text(cx, key), value?, None))),
            )
    })
}

/// Only validated owner/repo#number references; never follow a URL from tool output.
pub(super) fn link(reference: &str, kind: &str) -> Option<String> {
    let (repo, number) = reference.split_once('#')?;
    Some(format!("https://github.com/{repo}/{kind}/{number}"))
}
