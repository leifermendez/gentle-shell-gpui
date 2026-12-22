//! LAYER: Interface
//! The sidebar's thread card pieces: an agent tab's state icon, clock,
//! second line (next step or why it is stuck), progress bar with its stage
//! dots, and a workspace's per-state dots. What to show comes from
//! `gentle_core::sidebar_progress`; this only names and paints it.

use super::parts::ROW;
use super::*;
use crate::shared::language;
use gentle_core::sidebar_progress::{self as progress, Card, Elapsed, Filter, Line, ThreadState};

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

/// A thread tab's name.
fn filter_key(filter: Filter) -> &'static str {
    match filter {
        Filter::All => "workspace.sidebar.thread.filter.all",
        Filter::InProgress => "workspace.sidebar.thread.filter.in_progress",
        Filter::Waiting => "workspace.sidebar.thread.filter.waiting",
        Filter::Done => "workspace.sidebar.thread.filter.done",
    }
}

/// A workspace's tabs under the thread tab: those listed, and the finished
/// ones folded into an "N done" row. A tab that is no thread lists only
/// under All, like a thread with no plan.
pub(super) fn filter_threads(
    tabs: Vec<TabEntry>,
    filter: Filter,
) -> (Vec<TabEntry>, Vec<TabEntry>) {
    let cards: Vec<Card> = tabs
        .iter()
        .map(|tab| {
            tab.card().unwrap_or(Card {
                state: ThreadState::NoPlan,
                line: None,
                bar: None,
                since: None,
            })
        })
        .collect();
    let progress::Folded { shown, folded } = progress::fold(&cards, filter);
    let mut slots: Vec<Option<TabEntry>> = tabs.into_iter().map(Some).collect();
    let mut take = |picked: Vec<usize>| -> Vec<TabEntry> {
        picked.into_iter().filter_map(|i| slots[i].take()).collect()
    };
    (take(shown), take(folded))
}

/// Every stuck agent tab with its card, longest stuck first.
pub(super) fn needs_you(tabs: Vec<TabEntry>) -> Vec<(TabEntry, Card)> {
    let (tabs, cards): (Vec<TabEntry>, Vec<Card>) = tabs
        .into_iter()
        .filter_map(|tab| tab.card().map(|card| (tab, card)))
        .unzip();
    let order = progress::inbox(&cards);
    let mut slots: Vec<Option<(TabEntry, Card)>> = tabs.into_iter().zip(cards).map(Some).collect();
    order.into_iter().filter_map(|i| slots[i].take()).collect()
}

impl Workspace {
    /// Every workspace's tabs as the Accordion lists them.
    fn all_thread_tabs(&self, cx: &App) -> Vec<TabEntry> {
        (0..self.spaces.len())
            .flat_map(|index| self.accordion_tabs(index, cx))
            .collect()
    }

    /// All / In progress / Waiting / Done, each with how many threads it
    /// holds; none while no tab is a thread.
    pub(super) fn thread_filter_tabs(&self, cx: &mut Context<Self>) -> Option<Div> {
        let cards: Vec<Card> = self
            .all_thread_tabs(cx)
            .iter()
            .filter_map(TabEntry::card)
            .collect();
        if cards.is_empty() {
            return None;
        }
        let counts = progress::Counts::of(&cards);
        let current = self.thread_view.filter;
        Some(h_flex().flex_none().px_2().pb_1p5().gap_0p5().children(
            Filter::ALL.into_iter().enumerate().map(|(i, filter)| {
                let selected = filter == current;
                h_flex()
                    .id(("sidebar-thread-filter", i))
                    .debug_selector(move || format!("sidebar-thread-filter-{i}"))
                    .flex_1()
                    .min_w_0()
                    .h(rems(22. / 16.))
                    .px_1()
                    .gap_1()
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                    .text_color(if selected { ui::fg() } else { ui::muted() })
                    .when(selected, |d| d.bg(ui::raised()))
                    .when(!selected, |d| d.hover(|s| s.bg(ui::surface_hover())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.thread_view.filter = filter;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(language::text(cx, filter_key(filter))),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(ui::mono())
                            .text_color(ui::faint())
                            .child(counts.get(filter).to_string()),
                    )
            }),
        ))
    }

    /// What waits for the person or is blocked, in any workspace, longest
    /// stuck first; none while nothing is.
    pub(super) fn needs_you_inbox(&self, cx: &mut Context<Self>) -> Option<Div> {
        let inbox = needs_you(self.all_thread_tabs(cx));
        if inbox.is_empty() {
            return None;
        }
        let now = super::super::tab_order::now_ms();
        let header = h_flex()
            .px_2()
            .pt_2()
            .pb_1()
            .gap_1p5()
            .child(ui::section_label(language::text(
                cx,
                "workspace.sidebar.thread.inbox",
            )))
            .child(
                div()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(ui::SIDEBAR_METADATA_SIZE))
                    .text_color(ui::warning())
                    .child(inbox.len().to_string()),
            );
        Some(
            v_flex()
                .debug_selector(|| "sidebar-needs-you".into())
                .flex_none()
                .gap_px()
                .pb_1()
                .child(header)
                .children(
                    inbox
                        .iter()
                        .map(|(tab, card)| self.inbox_row(tab, card, now, cx)),
                ),
        )
    }

    /// One stuck thread: its state, title, workspace and reason, how long it
    /// has been stuck (bold past half an hour) and Reply or Open.
    fn inbox_row(
        &self,
        tab: &TabEntry,
        card: &Card,
        now: u64,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (space, index, id) = (tab.space, tab.index, tab.id);
        let place = self.spaces[space].name.to_string();
        let detail = match &card.line {
            Some(Line::Reason(reason)) => format!("{place} · {reason}"),
            _ => place,
        };
        let action = language::text(
            cx,
            if card.state == ThreadState::Waiting {
                "workspace.sidebar.thread.reply"
            } else {
                "workspace.sidebar.thread.open"
            },
        );
        let overdue = progress::overdue(card.since, now);
        h_flex()
            .id(("sidebar-needs-you", id))
            .debug_selector(move || format!("sidebar-needs-you-{id}"))
            .w_full()
            .min_w_0()
            .px_2()
            .py_1()
            .gap_1p5()
            .rounded_md()
            .cursor_pointer()
            .hover(|d| d.bg(ui::surface_hover()))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.open_sidebar_tab(space, index, event, window, cx)
            }))
            .child(state_icon(card.state))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(rems(ui::SIDEBAR_TEXT_SIZE / 16.))
                            .text_color(ui::fg())
                            .child(tab.title.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                            .text_color(state_tone(card.state))
                            .child(detail),
                    ),
            )
            .children(
                Self::thread_clock(card, now, cx)
                    .map(|clock| clock.when(overdue, |d| d.font_weight(FontWeight::BOLD))),
            )
            .child(
                div()
                    .id(("sidebar-needs-you-action", id))
                    .debug_selector(move || format!("sidebar-needs-you-action-{id}"))
                    .flex_none()
                    .h(rems(20. / 16.))
                    .px_1p5()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .bg(ui::well())
                    .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
                    .text_color(ui::fg())
                    .hover(|d| d.bg(ui::surface_hover()))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_sidebar_tab(space, index, event, window, cx)
                    }))
                    .child(action),
            )
    }

    /// The row finished threads fold into: "N done", opening in place.
    pub(super) fn done_fold_row(
        &self,
        space: usize,
        count: usize,
        indent: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = self.thread_view.unfolded.contains(&space);
        h_flex()
            .id(("sidebar-done-fold", space))
            .debug_selector(move || format!("sidebar-done-fold-{space}"))
            .flex_none()
            .w_full()
            .h(rems(ROW / 16.))
            .pl(rems((6. + indent) / 16.))
            .gap_1p5()
            .rounded_md()
            .cursor_pointer()
            .text_size(rems(ui::SIDEBAR_METADATA_SIZE / 16.))
            .text_color(ui::faint())
            .hover(|d| d.bg(ui::surface_hover()))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.thread_view.unfolded.remove(&space) {
                    this.thread_view.unfolded.insert(space);
                }
                cx.notify();
            }))
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall(),
            )
            .child(
                Icon::new(IconName::CircleCheck)
                    .xsmall()
                    .text_color(ui::success()),
            )
            .child(
                language::text(cx, "workspace.sidebar.thread.folded")
                    .replace("{n}", &count.to_string()),
            )
    }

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
    use super::{
        Filter, Line, PaneKind, SharedString, TabEntry, ThreadState, filter_threads, needs_you,
    };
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
            asleep: false,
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

    fn titled(mut tab: TabEntry, id: usize, title: &str) -> TabEntry {
        tab.id = id;
        tab.title = title.to_string().into();
        tab
    }

    fn ids(tabs: &[TabEntry]) -> Vec<usize> {
        tabs.iter().map(|tab| tab.id).collect()
    }

    #[test]
    fn the_thread_tabs_filter_and_fold_a_workspaces_tabs() {
        let terminal = titled(entry(PaneKind::Terminal), 1, "zsh");
        let mut working = titled(entry(PaneKind::Agent), 2, "Working");
        working.running = true;
        let done = titled(
            with_tasks(entry(PaneKind::Agent), vec![task("Ship", "done")]),
            3,
            "Shipped",
        );
        let mut waiting = titled(entry(PaneKind::Agent), 4, "Waiting");
        waiting.needs_you = true;
        let tabs = vec![terminal, working, done, waiting];

        let (shown, folded) = filter_threads(tabs.clone(), Filter::All);
        assert_eq!((ids(&shown), ids(&folded)), (vec![1, 2, 4], vec![3]));
        let (shown, folded) = filter_threads(tabs.clone(), Filter::InProgress);
        assert_eq!((ids(&shown), ids(&folded)), (vec![2], vec![]));
        let (shown, _) = filter_threads(tabs.clone(), Filter::Waiting);
        assert_eq!(ids(&shown), vec![4]);
        let (shown, _) = filter_threads(tabs, Filter::Done);
        assert_eq!(ids(&shown), vec![3]);
    }

    #[test]
    fn the_inbox_lists_stuck_agent_tabs_longest_stuck_first() {
        let mut late = titled(entry(PaneKind::Agent), 1, "Late");
        late.needs_you = true;
        late.thread.stuck_since = Some(9_000);
        let mut early = titled(entry(PaneKind::Agent), 2, "Early");
        early.failed = true;
        early.thread.stuck_since = Some(1_000);
        let mut working = titled(entry(PaneKind::Agent), 3, "Working");
        working.running = true;
        let terminal = titled(entry(PaneKind::Terminal), 4, "zsh");

        let inbox = needs_you(vec![late, working, terminal, early]);
        let order: Vec<(usize, ThreadState)> = inbox
            .iter()
            .map(|(tab, card)| (tab.id, card.state))
            .collect();
        assert_eq!(
            order,
            vec![(2, ThreadState::Blocked), (1, ThreadState::Waiting)]
        );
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
