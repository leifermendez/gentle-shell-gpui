//! LAYER: Interface
//! The sidebar's thread card pieces: an agent tab's state icon, clock,
//! second line (next step or why it is stuck), progress bar with its stage
//! dots, and a workspace's per-state dots. What to show comes from
//! `gentle_core::sidebar_progress`; this only names and paints it.

use super::*;
use crate::shared::language;
use gentle_core::sidebar_progress::{self as progress, Card, Elapsed, Line, ThreadState};

impl TabEntry {
    /// An agent tab reads as a thread card; other kinds keep their plain row.
    pub fn card(&self) -> Option<Card> {
        (self.kind == PaneKind::Agent).then(|| {
            progress::card(&progress::Thread {
                running: self.running,
                failed: self.failed,
                // Waiting with no titled dialog still waits; it just has no reason.
                dialog: self
                    .thread
                    .dialog
                    .as_deref()
                    .or(self.needs_you.then_some("")),
                tasks: self.todo.as_ref().map_or(&[], |todo| &todo.tasks),
                stuck_since: self.thread.stuck_since,
                last_active: (self.last_active > 0).then_some(self.last_active),
            })
        })
    }
}

/// A state's icon, in its tone.
pub(super) fn state_icon(state: ThreadState) -> Icon {
    let (icon, color) = match state {
        ThreadState::InProgress => (IconName::LoaderCircle, ui::accent()),
        ThreadState::Waiting => (IconName::MessageSquare, ui::warning()),
        ThreadState::Blocked => (IconName::OctagonX, ui::danger()),
        ThreadState::Done => (IconName::CircleCheck, ui::success()),
        ThreadState::NoPlan => (IconName::Circle, ui::faint()),
    };
    Icon::new(icon).small().text_color(color)
}

/// A state's name, for tooltips and the legend.
pub(super) fn state_key(state: ThreadState) -> &'static str {
    match state {
        ThreadState::InProgress => "workspace.sidebar.thread.state.in_progress",
        ThreadState::Waiting => "workspace.sidebar.thread.state.waiting",
        ThreadState::Blocked => "workspace.sidebar.thread.state.blocked",
        ThreadState::Done => "workspace.sidebar.thread.state.done",
        ThreadState::NoPlan => "workspace.sidebar.thread.state.no_plan",
    }
}

/// A state's tone: amber waiting, red blocked, else quiet.
pub(super) fn state_tone(state: ThreadState) -> Hsla {
    match state {
        ThreadState::Waiting => ui::warning(),
        ThreadState::Blocked => ui::danger(),
        ThreadState::InProgress => ui::accent(),
        ThreadState::Done => ui::success(),
        ThreadState::NoPlan => ui::faint(),
    }
}

/// How long ago, short: "now", "5m", "2h", "3d"; none when unknown.
pub(super) fn elapsed_text(elapsed: Elapsed, cx: &App) -> Option<String> {
    let (key, n) = match elapsed {
        Elapsed::Unknown => return None,
        Elapsed::Now => return Some(language::text(cx, "workspace.sidebar.thread.elapsed.now")),
        Elapsed::Minutes(n) => ("workspace.sidebar.thread.elapsed.minutes", n),
        Elapsed::Hours(n) => ("workspace.sidebar.thread.elapsed.hours", n),
        Elapsed::Days(n) => ("workspace.sidebar.thread.elapsed.days", n),
    };
    Some(language::text(cx, key).replace("{n}", &n.to_string()))
}

impl Workspace {
    /// The card's clock: amber or red from when it got stuck, grey from its
    /// last change otherwise.
    pub(super) fn thread_clock(card: &Card, now_ms: u64, cx: &App) -> Option<Div> {
        let text = elapsed_text(progress::elapsed(card.since, now_ms), cx)?;
        let color = if card.state.stuck() {
            state_tone(card.state)
        } else {
            ui::faint()
        };
        Some(
            div()
                .flex_none()
                .font_family(ui::mono())
                .text_size(ui::code_rems(ui::SIDEBAR_METADATA_SIZE))
                .text_color(color)
                .child(text),
        )
    }

    /// The card's second and third lines under the tab's row, lined up with
    /// its title; none when there is nothing to say.
    pub(super) fn thread_lines(tab: &TabEntry, card: &Card, indent: f32, cx: &App) -> Option<Div> {
        let line = match &card.line {
            Some(Line::Next(step)) => Some((
                language::text(cx, "workspace.sidebar.thread.next").replace("{step}", step),
                ui::muted(),
            )),
            Some(Line::Reason(reason)) => Some((reason.clone(), state_tone(card.state))),
            None if card.state == ThreadState::NoPlan => Some((
                language::text(cx, "workspace.sidebar.thread.no_steps"),
                ui::faint(),
            )),
            None => None,
        };
        let stage = tab
            .shown
            .then(|| progress::stage(tab.thread.phase))
            .flatten();
        if line.is_none() && card.bar.is_none() {
            return None;
        }
        Some(
            v_flex()
                .w_full()
                .min_w_0()
                // The kind icon's box and gap, so the lines start under the title.
                .pl(rems((6. + indent + 16. + 6.) / 16.))
                .pr_2()
                .pb_1()
                .gap_0p5()
                .when_some(line, |d, (text, color)| {
                    d.child(
                        div()
                            .id(("sidebar-thread-line", tab.id))
                            .debug_selector(move || format!("sidebar-thread-line-{}", tab.id))
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                            .text_color(color)
                            .child(text),
                    )
                })
                .when_some(card.bar, |d, (done, total)| {
                    d.child(Self::thread_bar(tab.id, done, total, card.state, stage))
                }),
        )
    }

    /// Done over total as a thin bar and its count; the shown thread adds
    /// one dot per ODD stage, lit up to the current one.
    fn thread_bar(
        id: usize,
        done: usize,
        total: usize,
        state: ThreadState,
        stage: Option<usize>,
    ) -> Div {
        let fill = if state.stuck() {
            state_tone(state)
        } else {
            ui::accent()
        };
        h_flex()
            .debug_selector(move || format!("sidebar-thread-bar-{id}"))
            .w_full()
            .min_w_0()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(3.))
                    .rounded_full()
                    .bg(ui::well())
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(fill)
                            .w(relative(done as f32 / total.max(1) as f32)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(ui::SIDEBAR_METADATA_SIZE))
                    .text_color(ui::faint())
                    .child(format!("{done}/{total}")),
            )
            .when_some(stage, |d, current| {
                d.child(
                    h_flex()
                        .debug_selector(move || format!("sidebar-thread-stages-{id}"))
                        .flex_none()
                        .gap(px(2.))
                        .children((0..progress::STAGES).map(|i| {
                            div().size(px(4.)).rounded_full().bg(if i < current {
                                ui::muted()
                            } else if i == current {
                                ui::accent()
                            } else {
                                ui::well()
                            })
                        })),
                )
            })
    }

    /// A workspace's per-state dots, each with its count, in state order.
    pub(super) fn space_state_dots(&self, index: usize, cx: &App) -> Option<Div> {
        let cards: Vec<Card> = self
            .sidebar_tabs(index, cx)
            .iter()
            .filter_map(TabEntry::card)
            .collect();
        let dots = progress::dots(&cards);
        (!dots.is_empty()).then(|| {
            h_flex()
                .debug_selector(move || format!("sidebar-space-dots-{index}"))
                .flex_none()
                .gap_1()
                .children(dots.into_iter().map(|(state, count)| {
                    h_flex()
                        .gap_0p5()
                        .child(
                            div()
                                .size(rems(6. / 16.))
                                .rounded_full()
                                .bg(state_tone(state)),
                        )
                        .child(
                            div()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(ui::SIDEBAR_METADATA_SIZE))
                                .text_color(ui::faint())
                                .child(count.to_string()),
                        )
                }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, PaneKind, SharedString, TabEntry, ThreadState};
    use gentle_core::tools::TodoTask;

    fn entry(kind: PaneKind) -> TabEntry {
        TabEntry {
            space: 0,
            index: 0,
            id: 1,
            pane: None,
            title: "Fix login".into(),
            kind,
            shown: false,
            pinned: false,
            running: false,
            needs_you: false,
            failed: false,
            panes: 1,
            todo: None,
            thread: Default::default(),
            last_active: 0,
        }
    }

    fn task(title: &str, status: &str) -> TodoTask {
        TodoTask {
            title: title.into(),
            status: status.into(),
            note: None,
        }
    }

    fn with_tasks(mut tab: TabEntry, tasks: Vec<TodoTask>) -> TabEntry {
        tab.todo = Some(crate::features::session::TodoBrief {
            progress: gentle_core::todo_view::Progress::of(&tasks),
            lines: SharedString::default(),
            tasks: tasks.into(),
        });
        tab
    }

    #[test]
    fn only_agent_tabs_read_as_thread_cards() {
        assert!(entry(PaneKind::Terminal).card().is_none());
        let card = entry(PaneKind::Agent).card().unwrap();
        assert_eq!(card.state, ThreadState::NoPlan);
        assert_eq!(card.since, None);
    }

    #[test]
    fn an_agent_tab_waiting_without_a_dialog_title_still_waits() {
        let mut tab = entry(PaneKind::Agent);
        tab.needs_you = true;
        tab.thread.stuck_since = Some(5);
        let card = tab.card().unwrap();
        assert_eq!(card.state, ThreadState::Waiting);
        assert_eq!(card.line, None);
        assert_eq!(card.since, Some(5));

        tab.thread.dialog = Some("Allow git push?".into());
        assert_eq!(
            tab.card().unwrap().line,
            Some(Line::Reason("Allow git push?".into()))
        );
    }

    #[test]
    fn an_agent_tab_card_carries_its_next_step_bar_and_last_change() {
        let mut tab = with_tasks(
            entry(PaneKind::Agent),
            vec![
                task("Write tests", "done"),
                task("Open PR to main", "pending"),
            ],
        );
        tab.running = true;
        tab.last_active = 42;
        let card = tab.card().unwrap();
        assert_eq!(card.state, ThreadState::InProgress);
        assert_eq!(card.line, Some(Line::Next("Open PR to main".into())));
        assert_eq!(card.bar, Some((1, 2)));
        assert_eq!(card.since, Some(42));
    }
}
