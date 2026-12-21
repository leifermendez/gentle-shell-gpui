//! Chat navigation and role lanes for this pane's live transcript. The chart
//! uses event numbers, not invented timestamps, owners or deployment stages.

use gentle_core::todo_view;
use gentle_core::transcript::{
    ToolStatus,
    lanes::{self, Role},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::features::session::{SessionEvent, SessionView};
use crate::shared::{
    button::ActionButton,
    language::text,
    ui::{self, ScrollArea as _},
};

fn label(role: Role<'_>, cx: &App) -> String {
    match role {
        Role::User => text(cx, "session.lanes.you"),
        Role::Assistant => text(cx, "session.agents.column.agent"),
        Role::Helper(name) => gentle_core::text::first_line(name, 40),
        Role::Files => text(cx, "session.paths.section"),
        Role::Terminal => text(cx, "workspace.pane_kind.terminal"),
        Role::Tools => text(cx, "session.agents.column.tools"),
        Role::System => text(cx, "session.lanes.system"),
    }
}

fn status(state: ToolStatus, cx: &App) -> (String, Hsla) {
    match state {
        ToolStatus::Done => (text(cx, "session.view.done"), ui::success()),
        ToolStatus::Running => (text(cx, "session.todo.board_working"), ui::info()),
        ToolStatus::Failed => (text(cx, "session.view.failed"), ui::danger()),
    }
}

impl SessionView {
    pub(super) fn activity_header(
        &self,
        width: f32,
        activity: &gentle_core::run_panel::RunActivity<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let local = !self.is_remote() && self.canvas.is_none();
        let full = width
            >= if local {
                gentle_core::chat_width::FULL_HEADER_WIDTH
            } else {
                450.
            };
        let tools = local && width >= 330.;
        let mut tabs = h_flex()
            .flex_none()
            .gap(rems(2. / 16.))
            .p(rems(2. / 16.))
            .bg(ui::raised())
            .rounded_lg()
            .border_1()
            .border_color(ui::border());
        for (id, icon, title) in [
            ("activity-chat", Some("chat"), "session.lanes.chat"),
            (
                "activity-terminal",
                Some("bash"),
                "workspace.pane_kind.terminal",
            ),
            ("activity-changes", Some("read"), "files.tree.tab.changes"),
            ("activity-diagram", None, "genui.diagram.title"),
        ] {
            if !tools && matches!(id, "activity-terminal" | "activity-changes") {
                continue;
            }
            let selected = match id {
                "activity-diagram" => self.diagram_open,
                "activity-chat" => !self.diagram_open,
                _ => false,
            };
            let title = text(cx, title);
            let ink = if selected { ui::fg() } else { ui::faint() };
            let icon = icon.map_or_else(
                || {
                    Icon::new(IconName::Workflow)
                        .size(rems(14. / 16.))
                        .text_color(ink)
                },
                |name| ui::factory_icon(name, 14., ink),
            );
            let label = full && id != "activity-diagram";
            let count = self.git.snapshot.as_ref().map_or(0, |s| s.files.len());
            tabs = tabs.child(
                h_flex()
                    .id(id)
                    .debug_selector(move || id.into())
                    .flex_none()
                    .justify_center()
                    .gap(rems(6. / 16.))
                    .rounded(rems(8. / 16.))
                    .cursor_pointer()
                    .text_size(rems(14. / 16.))
                    .text_color(ink)
                    .whitespace_nowrap()
                    .child(icon)
                    .when(label, |d| d.px_3().child(title.clone()))
                    .when(!label, |d| d.w(rems(30. / 16.)))
                    .when(label && id == "activity-changes" && count > 0, |d| {
                        d.child(
                            div()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(11.))
                                .child(count.to_string()),
                        )
                    })
                    .tooltip(move |window, cx| ui::tooltip(title.clone()).build(window, cx))
                    .h(rems(30. / 16.))
                    .when(!selected, |d| {
                        d.hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                    })
                    .when(selected, |d| {
                        d.bg(ui::surface())
                            .border_1()
                            .border_color(ui::border())
                            .shadow(ui::elevation(ui::Elevation::Card))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| match id {
                        "activity-terminal" => cx.emit(SessionEvent::ToggleTerminal),
                        "activity-changes" => cx.emit(SessionEvent::FocusChanges),
                        _ => {
                            this.diagram_open = id == "activity-diagram";
                            this.diagram_end = None;
                            cx.notify();
                        }
                    })),
            );
        }
        let (state, tone) = if self.needs_you() || self.desktop.sections().question_pending() {
            ("person", ui::warning())
        } else if self.busy() || self.is_running_shell() {
            ("spin", ui::info())
        } else if activity
            .recent
            .last()
            .is_some_and(|s| s.status == ToolStatus::Failed)
        {
            ("error", ui::danger())
        } else if !self.todo.tasks.is_empty()
            && todo_view::Progress::of(&self.todo.tasks).finished()
        {
            ("done", ui::success())
        } else {
            ("clock", ui::faint())
        };
        v_flex()
            .w_full()
            .min_w_0()
            .flex_none()
            .gap_2()
            .bg(ui::panel())
            .border_b_1()
            .border_color(ui::border())
            .py_3()
            .px(if full { rems(1.5) } else { rems(0.75) })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(rems(10. / 16.))
                    .when(width >= 330., |row| {
                        row.child(ui::factory_icon(state, 18., tone))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(rems(18. / 16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui::fg())
                            .child(
                                self.chrome
                                    .as_ref()
                                    .map_or_else(|| self.title(), |c| c.title.clone()),
                            ),
                    )
                    .child(tabs),
            )
            .when(!self.diagram_open, |d| {
                d.child(self.run_progress(activity, cx))
            })
    }

    pub(super) fn render_lanes(&self, rem: Pixels, cx: &mut Context<Self>) -> Div {
        let width = self.pane_width.get() * 16. / f32::from(rem);
        let (label_width, column_width) = if width < 370. {
            (84., 64.)
        } else if width < 600. {
            (116., 104.)
        } else {
            (200., 104.)
        };
        let columns = ((width - label_width - 42.) / column_width)
            .floor()
            .clamp(2., 10.) as usize;
        let items = &self.transcript.items;
        let end = self.diagram_end.unwrap_or(items.len()).min(items.len());
        let start = end.saturating_sub(columns);
        let steps = lanes::page(items, self.diagram_end, columns);
        let mut roles = Vec::with_capacity(steps.len());
        for step in &steps {
            if !roles.contains(&step.role) {
                roles.push(step.role);
            }
        }
        let now = end == items.len();
        let mut chart = v_flex()
            .min_w(rems((label_width + columns as f32 * column_width) / 16.))
            .rounded(rems(14. / 16.))
            .overflow_hidden()
            .bg(ui::surface())
            .border_1()
            .border_color(ui::border())
            .child(
                h_flex()
                    .h_10()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_sm()
                            .text_color(ui::fg())
                            .child(text(cx, "session.lanes.title")),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_1()
                            .child(
                                ActionButton::new("lanes-back")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ChevronLeft)
                                    .debug_selector(|| "lanes-back".into())
                                    .tooltip(text(cx, "session.lanes.previous"))
                                    .disabled(start == 0)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.diagram_end = Some(start);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .font_family(ui::mono())
                                    .text_size(ui::code_rems(11.))
                                    .text_color(ui::muted())
                                    .child(format!("{}–{end} / {}", start + 1, items.len())),
                            )
                            .child(
                                ActionButton::new("lanes-forward")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ChevronRight)
                                    .debug_selector(|| "lanes-forward".into())
                                    .tooltip(text(cx, "session.lanes.next"))
                                    .disabled(now)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let next = end + columns;
                                        this.diagram_end =
                                            (next < this.transcript.items.len()).then_some(next);
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        let mut ticks = h_flex()
            .h_8()
            .pl(rems(label_width / 16.))
            .text_color(ui::faint())
            .font_family(ui::mono())
            .text_size(ui::code_rems(11.));
        for step in &steps {
            let live = now && step.index + 1 == end;
            ticks = ticks.child(
                h_flex().flex_1().justify_center().child(
                    div()
                        .rounded_sm()
                        .px_1p5()
                        .py_0p5()
                        .when(live, |d| d.bg(ui::info()).text_color(ui::panel()))
                        .child(if live {
                            text(cx, "session.lanes.latest")
                        } else {
                            format!("#{}", step.index + 1)
                        }),
                ),
            );
        }
        chart = chart.child(ticks);
        for role in roles {
            let active = steps
                .iter()
                .any(|s| s.role == role && s.status == ToolStatus::Running);
            let mut row = h_flex()
                .h(rems(46. / 16.))
                .items_center()
                .border_t_1()
                .border_color(ui::border())
                .when(active, |d| d.bg(ui::info().opacity(0.06)))
                .when(role == Role::User, |d| d.bg(ui::warning().opacity(0.06)))
                .child(
                    div()
                        .w(rems(label_width / 16.))
                        .px_4()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if active { ui::info() } else { ui::fg() })
                        .child(label(role, cx)),
                );
            for step in &steps {
                let ix = step.index;
                let current = now && ix + 1 == end;
                let mut cell = h_flex()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_1()
                    .border_l_1()
                    .border_color(ui::border())
                    .when(current, |d| d.border_l_2().border_color(ui::info()));
                if role == step.role {
                    let (state, tone) = status(step.status, cx);
                    let name = step
                        .tool
                        .map_or_else(|| label(role, cx), |s| gentle_core::text::first_line(s, 40));
                    let mut tip = format!("{name} · {state}");
                    if let Some(ms) = step.duration_ms {
                        tip.push_str(&format!(" · {ms} ms"));
                    }
                    let live = step.status == ToolStatus::Running;
                    cell = cell.child(
                        h_flex()
                            .id(("lane-item", ix))
                            .debug_selector(move || format!("lane-item-{ix}"))
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .px_2()
                            .h(rems(26. / 16.))
                            .rounded(rems(6. / 16.))
                            .border_1()
                            .border_color(tone.opacity(0.5))
                            .bg(if live { tone } else { tone.opacity(0.22) })
                            .text_color(if live { ui::surface() } else { ui::fg() })
                            .text_xs()
                            .cursor_pointer()
                            .hover(|s| s.border_color(tone))
                            .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.diagram_open = false;
                                this.diagram_end = None;
                                // A collapsed run has a single visible summary.
                                // Resolve it on click, never on a streaming frame.
                                let row = (0..=ix).rev().find(|&i| {
                                    this.list.group(i) != Some(super::GroupRow::Hidden)
                                        && this.transcript.items.get(i).is_some_and(|item| {
                                            super::assistant_visible(item, this.list.thinking())
                                        })
                                });
                                this.glide_to_item(row.unwrap_or(0), cx);
                            }))
                            .child(div().min_w_0().truncate().child(format!(
                                "{} {name}",
                                match step.status {
                                    ToolStatus::Done => "✓",
                                    ToolStatus::Running => "▶",
                                    ToolStatus::Failed => "×",
                                }
                            ))),
                    );
                }
                row = row.child(cell);
            }
            chart = chart.child(row);
        }
        if let Some(last) = steps.last() {
            let (state, tone) = status(last.status, cx);
            let current = todo_view::current(&self.todo.tasks);
            let card = |title: String, body: String, color: Hsla| {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .bg(color.opacity(0.10))
                    .child(
                        div()
                            .truncate()
                            .font_family(ui::mono())
                            .text_size(ui::code_rems(11.))
                            .text_color(ui::muted())
                            .child(title.to_uppercase()),
                    )
                    .child(div().truncate().text_sm().text_color(ui::fg()).child(body))
            };
            chart = chart.child(
                h_flex()
                    .p_4()
                    .gap_2()
                    .child(card(state, label(last.role, cx), tone))
                    .when_some(current, |d, task| {
                        d.child(card(
                            text(cx, "session.todo.panel_tasks"),
                            gentle_core::text::first_line(&task.title, 100),
                            ui::warning(),
                        ))
                    }),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(crate::shared::themes::palette(|p| p.window_bg))
            .child(
                v_flex()
                    .id("activity-lanes")
                    .size_full()
                    .scroll_xy()
                    .p_4()
                    .child(chart.flex_none()),
            )
    }
}
