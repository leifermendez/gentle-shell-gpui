//! The expanded navigator's timeline. A pin keeps its place even as the
//! session changes state; its node and subtitle still show the live status.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Group {
    Pinned,
    Attention,
    Waiting,
    Running,
    Commands,
    Done,
}

impl TabEntry {
    pub(super) fn group(&self) -> Group {
        if self.pinned {
            Group::Pinned
        } else if self.needs_you || self.failed || self.blocked() {
            Group::Attention
        } else if self.running {
            Group::Running
        } else if self.finished() {
            Group::Done
        } else {
            Group::Waiting
        }
    }

    fn blocked(&self) -> bool {
        self.todo.as_ref().is_some_and(|t| t.progress.blocked > 0)
    }

    fn finished(&self) -> bool {
        self.todo.as_ref().is_some_and(|t| t.progress.finished())
    }

    pub(super) fn status(&self) -> (&'static str, Hsla, &'static str) {
        if self.needs_you {
            ("pause", ui::warning(), "bots.status.waiting")
        } else if self.failed {
            ("error", ui::danger(), "session.view.failed")
        } else if self.blocked() {
            ("error", ui::danger(), "workspace.factory.blocked")
        } else if self.running {
            ("spin", ui::info(), "session.view.running")
        } else if self.finished() {
            ("check", ui::success(), "session.todo.all_done")
        } else if self.kind == PaneKind::Agent {
            ("clock", ui::muted(), "bots.state.idle")
        } else {
            ("dot", ui::muted(), "workspace.factory.open")
        }
    }
}

/// The 18 px node covers the spine. End the last segment at the node,
/// not at the bottom of its (possibly multi-line) row.
pub(super) fn spine(first: bool, last: bool) -> Div {
    div()
        .absolute()
        .left(rems(8. / 16.))
        .w(rems(2. / 16.))
        .top(rems(if first { 11. / 16. } else { 0. }))
        .when(last, |d| d.h(rems(15. / 16.)))
        .when(!last, |d| d.bottom_0())
        .bg(ui::border())
}

pub(super) fn node(icon: &'static str, color: Hsla) -> Div {
    h_flex()
        .relative()
        .flex_none()
        .mt(rems(6. / 16.))
        .size(rems(18. / 16.))
        .justify_center()
        .rounded_full()
        .bg(ui::panel())
        .child(ui::factory_icon(icon, 16., color))
}

pub(super) fn heading(group: Group, count: usize, first: bool, cx: &App) -> Div {
    let (key, color) = match group {
        Group::Pinned => ("workspace.factory.pinned", ui::fg()),
        Group::Attention => ("workspace.factory.attention", ui::warning()),
        Group::Waiting => ("workspace.factory.waiting", ui::fg()),
        Group::Running => ("workspace.factory.running", ui::info()),
        Group::Commands => ("workspace.palette.commands", ui::fg()),
        Group::Done => ("workspace.factory.done", ui::success()),
    };
    h_flex()
        .relative()
        .flex_none()
        .w_full()
        .min_w_0()
        .child(spine(first, false))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .pt(rems(if first { 2. } else { 14. } / 16.))
                .pb_1()
                .pl(rems(28. / 16.))
                .gap_2()
                .line_height(rems(18. / 16.))
                .child(
                    ui::section_label(language::text(cx, key))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(11. / 16.))
                        .text_color(color),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(ui::mono())
                        .text_size(ui::code_rems(11.))
                        .text_color(ui::muted())
                        .child(count.to_string()),
                ),
        )
}

impl Workspace {
    pub(super) fn tab_age(&self, id: usize, cx: &App) -> Option<String> {
        let stamp = self.tab_stamps(id);
        let then = stamp.active.max(stamp.opened);
        if then == 0 {
            return None;
        }
        let mins = workspaces::now().saturating_sub(then / 1000) / 60;
        let (amount, unit) = match mins {
            0 => return Some(language::text(cx, "date.relative.now")),
            1..60 => (mins, "date.relative.minutes"),
            60..1440 => (mins / 60, "date.relative.hours"),
            _ => (mins / 1440, "date.relative.days"),
        };
        Some(format!("{amount}{}", language::text(cx, unit)))
    }

    pub(super) fn factory_commands(first: bool, last: bool, cx: &mut Context<Self>) -> Div {
        v_flex()
            .flex_none()
            .child(heading(Group::Commands, 2, first, cx))
            .child(command(
                "sidebar-add-agent",
                "workspace.menu.new_agent_tab",
                &NewTab,
                false,
                cx.listener(|this, _, window, cx| this.on_new_tab(&NewTab, window, cx)),
                cx,
            ))
            .child(command(
                "sidebar-add-terminal",
                "workspace.menu.new_terminal_tab",
                &NewTerminalTab,
                last,
                cx.listener(|this, _, window, cx| {
                    this.on_new_terminal_tab(&NewTerminalTab, window, cx)
                }),
                cx,
            ))
    }
}

fn command(
    id: &'static str,
    label: &'static str,
    action: &dyn gpui_kit::Action,
    last: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let title = language::text(cx, label);
    let tip = ui::with_action_keys(&title, action, None, cx);
    h_flex()
        .id(id)
        .relative()
        .flex_none()
        .items_start()
        .gap_2p5()
        .rounded_lg()
        .cursor_pointer()
        .hover(|s| s.bg(ui::surface_hover()))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_click(on_click)
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(spine(false, last))
        .child(node("bolt", ui::info()))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .items_start()
                .py(rems(5. / 16.))
                .gap(rems(3. / 16.))
                .font_weight(FontWeight::MEDIUM)
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_sm()
                        .line_height(rems(18. / 16.))
                        .text_color(ui::fg())
                        .child(title),
                )
                .when_some(ui::action_keys(action, None, cx), |d, keys| {
                    d.child(
                        div()
                            .max_w_full()
                            .truncate()
                            .px_1p5()
                            .rounded(rems(4. / 16.))
                            .font_family(ui::mono())
                            .line_height(rems(20. / 16.))
                            .text_size(ui::code_rems(11.))
                            .bg(ui::blue_bg())
                            .text_color(ui::blue_on())
                            .child(keys),
                    )
                }),
        )
}
