//! LAYER: Interface
//! BigO: O(n) score:3
//! keywords: [AcpRender, ToolCallCard, PermissionCard, SignInCard]
//! GOAL: Draw an external agent tab: header pickers, transcript, permission prompt, composer and status cards.

use gentle_core::acp::conversation::{Entry, Phase};
use gentle_core::acp::{PermissionKind, PlanEntry, ToolCall, ToolContent, ToolStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{AcpView, Status};
use crate::shared::button::ActionButton;
use crate::shared::language;
use crate::shared::ui;

/// Lines of a tool call's text output shown under its title.
const TOOL_LINES: usize = 12;
/// The widest the transcript column grows (px at 100%).
const COLUMN_W: f32 = 820.;

impl AcpView {
    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let running = self.chat.phase != Phase::Idle;
        h_flex()
            .flex_none()
            .h(rems(38. / 16.))
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(ui::border())
            .child(
                Icon::new(IconName::Sparkles)
                    .small()
                    .text_color(ui::accent()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(rems(13. / 16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui::fg())
                    .child(self.agent.name),
            )
            .child(div().flex_1().min_w_0())
            .children(self.option_picker("mode", cx))
            .children(self.option_picker("model", cx))
            .when_some(self.chat.usage, |d, (used, size)| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(ui::faint())
                        .child(format!("{}%", usage_percent(used, size))),
                )
            })
            .when(running, |d| {
                d.child(Spinner::new().xsmall().color(ui::muted())).child(
                    ActionButton::new("acp-stop")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Square))
                        .tooltip(language::text(cx, "acp.stop"))
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                )
            })
            .child(
                ActionButton::new("acp-restart")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::RefreshCw))
                    .tooltip(language::text(cx, "acp.restart"))
                    .on_click(cx.listener(|this, _, _, cx| this.restart(cx))),
            )
    }

    /// A dropdown for session option `id`, when the agent offers it.
    fn option_picker(&self, id: &'static str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let option = self.chat.option(id)?.clone();
        let label = option.current_name().unwrap_or(&option.current).to_string();
        let weak = cx.entity().downgrade();
        Some(
            ActionButton::new(SharedString::from(format!("acp-option-{id}")))
                .ghost()
                .xsmall()
                .label(label)
                .tooltip(option.name.clone())
                .dropdown_caret(true)
                .disabled(self.chat.phase != Phase::Idle)
                .dropdown_menu(move |menu, window, _| {
                    let menu = menu
                        .max_h(rems(380. / 16.).to_pixels(window.rem_size()))
                        .scrollable(true);
                    option.choices.iter().fold(menu, |menu, choice| {
                        let weak = weak.clone();
                        let value = choice.value.clone();
                        menu.item(
                            PopupMenuItem::new(choice.name.clone())
                                .checked(choice.value == option.current)
                                .on_click(move |_, _, cx| {
                                    let _ = weak.update(cx, |this, cx| this.choose(id, &value, cx));
                                }),
                        )
                    })
                })
                .into_any_element(),
        )
    }

    fn render_transcript(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries = self
            .chat
            .entries
            .iter()
            .enumerate()
            .map(|(ix, entry)| match entry {
                Entry::User(text) => h_flex()
                    .justify_end()
                    .child(
                        div()
                            .max_w(relative(0.85))
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .bg(ui::surface())
                            .text_sm()
                            .text_color(ui::fg())
                            .whitespace_normal()
                            .child(text.clone()),
                    )
                    .into_any_element(),
                Entry::Agent(text) => match self.markdown.get(ix).and_then(Option::as_ref) {
                    Some((state, _)) => div()
                        .child(
                            TextView::new(state)
                                .selectable(true)
                                .style(ui::prose_style())
                                .list_style(ui::prose_list_style()),
                        )
                        .into_any_element(),
                    None => div().text_sm().child(text.clone()).into_any_element(),
                },
                Entry::Thought(text) => div()
                    .pl_3()
                    .border_l_2()
                    .border_color(ui::border())
                    .text_xs()
                    .italic()
                    .text_color(ui::faint())
                    .whitespace_normal()
                    .child(text.clone())
                    .into_any_element(),
                Entry::Tool(call) => tool_card(ix, call),
                Entry::Plan(plan) => plan_card(plan, cx),
                Entry::Notice(text) => {
                    let shown = language::text_or(cx, text, text);
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(ui::warning())
                        .child(Icon::new(IconName::CircleAlert).xsmall())
                        .child(div().flex_1().min_w_0().whitespace_normal().child(shown))
                        .into_any_element()
                }
            });
        let empty = self.chat.entries.is_empty();
        div()
            .id("acp-transcript")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(COLUMN_W / 16.))
                    .mx_auto()
                    .px_4()
                    .py_4()
                    .gap_3()
                    .when(empty, |d| {
                        d.child(
                            div()
                                .py_8()
                                .text_center()
                                .text_sm()
                                .text_color(ui::muted())
                                .child(format!(
                                    "{} {}",
                                    self.agent.name,
                                    language::text(cx, "acp.empty")
                                )),
                        )
                    })
                    .children(entries),
            )
            .into_any_element()
    }

    /// The open permission request: the tool call and the agent's options.
    fn render_permission(&self, cx: &mut Context<Self>) -> Option<Div> {
        let request = self.chat.permission()?;
        let title = if request.title.is_empty() {
            request.tool_call_id.clone()
        } else {
            request.title.clone()
        };
        let buttons = request.options.iter().enumerate().map(|(ix, option)| {
            let id = option.id.clone();
            let button = ActionButton::new(("acp-permission", ix))
                .small()
                .label(option.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| this.allow(&id, cx)));
            match option.kind {
                PermissionKind::AllowOnce => button.primary(),
                PermissionKind::AllowAlways => button.secondary(),
                PermissionKind::RejectOnce | PermissionKind::RejectAlways => button.ghost(),
                PermissionKind::Other => button.outline(),
            }
        });
        Some(
            ui::card()
                .flex_none()
                .mx_4()
                .mb_2()
                .p_3()
                .gap_2()
                .border_color(ui::accent().opacity(0.4))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Icon::new(IconName::ShieldCheck)
                                .xsmall()
                                .text_color(ui::accent()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .text_color(ui::fg())
                                .whitespace_normal()
                                .child(format!(
                                    "{} {}: {title}",
                                    self.agent.name,
                                    language::text(cx, "acp.permission.wants")
                                )),
                        ),
                )
                .child(
                    h_flex().flex_wrap().gap_2().children(buttons).child(
                        ActionButton::new("acp-permission-cancel")
                            .small()
                            .ghost()
                            .label(language::text(cx, "acp.permission.dismiss"))
                            .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                    ),
                ),
        )
    }

    fn render_composer(&self, cx: &mut Context<Self>) -> Div {
        let idle = self.chat.phase == Phase::Idle && self.status == Status::Ready;
        let empty = self.composer.read(cx).value().trim().is_empty();
        h_flex()
            .flex_none()
            .mx_4()
            .mb_3()
            .gap_2()
            .child(
                ui::field()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .py_2()
                    .child(Input::new(&self.composer).appearance(false).small()),
            )
            .child(
                ActionButton::new("acp-send")
                    .primary()
                    .small()
                    .icon(Icon::new(IconName::ArrowUp))
                    .tooltip(language::text(cx, "acp.send"))
                    .disabled(!idle || empty)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
    }

    /// What the tab shows instead of a conversation, or under an ended one.
    fn render_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let name = self.agent.name;
        let card = |icon: IconName, color: Hsla, title: String| {
            ui::card()
                .flex_none()
                .mx_4()
                .my_4()
                .p_4()
                .gap_3()
                .border_color(color.opacity(0.35))
                .child(
                    h_flex()
                        .gap_2()
                        .child(Icon::new(icon).small().text_color(color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui::fg())
                                .whitespace_normal()
                                .child(title),
                        ),
                )
        };
        let hint = |text: String| {
            div()
                .text_sm()
                .text_color(ui::muted())
                .whitespace_normal()
                .child(text)
        };
        let mono = |text: String| {
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(ui::surface())
                .font_family(ui::mono())
                .text_size(ui::code_rems(11.5))
                .text_color(ui::fg())
                .whitespace_normal()
                .child(text)
        };
        let retry = |label: &'static str, cx: &mut Context<Self>| {
            ActionButton::new(SharedString::from(format!("acp-{label}")))
                .small()
                .ghost()
                .icon(Icon::new(IconName::RefreshCw))
                .label(language::text(cx, label))
                .on_click(cx.listener(|this, _, _, cx| this.restart(cx)))
        };
        let element = match &self.status {
            Status::Ready => return None,
            Status::Starting => h_flex()
                .flex_1()
                .justify_center()
                .py_8()
                .gap_2()
                .text_sm()
                .text_color(ui::muted())
                .child(Spinner::new().small().color(ui::muted()))
                .child(format!("{} {name}…", language::text(cx, "acp.starting")))
                .into_any_element(),
            Status::NotInstalled => card(
                IconName::Download,
                ui::warning(),
                format!("{name} {}", language::text(cx, "acp.not_installed.title")),
            )
            .child(hint(language::text(cx, "acp.not_installed.hint")))
            .child(mono(self.agent.install_hint.to_string()))
            .child(
                h_flex()
                    .gap_2()
                    .child({
                        let install = self.agent.install_hint;
                        ActionButton::new("acp-copy-install")
                            .small()
                            .secondary()
                            .icon(Icon::new(IconName::Copy))
                            .label(language::text(cx, "acp.copy"))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    install.to_string(),
                                ))
                            })
                    })
                    .child(retry("acp.retry", cx)),
            )
            .into_any_element(),
            Status::SignedOut { .. } => card(
                IconName::LogIn,
                ui::accent(),
                format!("{} {name}", language::text(cx, "acp.sign_in.title")),
            )
            .child(hint(language::text(cx, "acp.sign_in.hint")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        ActionButton::new("acp-sign-in")
                            .small()
                            .primary()
                            .icon(Icon::new(IconName::LogIn))
                            .label(format!(
                                "{} {name}",
                                language::text(cx, "acp.sign_in.button")
                            ))
                            .on_click(cx.listener(|this, _, window, cx| this.sign_in(window, cx))),
                    )
                    .child(retry("acp.sign_in.done", cx)),
            )
            .into_any_element(),
            Status::Failed(message) => card(
                IconName::CircleAlert,
                ui::danger(),
                format!("{name} {}", language::text(cx, "acp.failed")),
            )
            .child(mono(message.clone()))
            .child(h_flex().child(retry("acp.retry", cx)))
            .into_any_element(),
            Status::Exited(code) => {
                let title = match code {
                    Some(code) => format!("{name} {} ({code})", language::text(cx, "acp.exited")),
                    None => format!("{name} {}", language::text(cx, "acp.exited")),
                };
                let said: Vec<String> = self.stderr.iter().cloned().collect();
                card(IconName::CircleAlert, ui::warning(), title)
                    .when(!said.is_empty(), |d| d.child(mono(said.join("\n"))))
                    .child(h_flex().child(retry("acp.restart", cx)))
                    .into_any_element()
            }
        };
        Some(element)
    }
}

/// A tool call: its status, title and kind, then its text and diffs.
fn tool_card(ix: usize, call: &ToolCall) -> AnyElement {
    let (icon, color) = match call.status {
        ToolStatus::Pending | ToolStatus::InProgress => (IconName::LoaderCircle, ui::muted()),
        ToolStatus::Completed => (IconName::CircleCheck, ui::success()),
        ToolStatus::Failed => (IconName::CircleX, ui::danger()),
    };
    let title = if call.title.is_empty() {
        call.kind.clone()
    } else {
        call.title.clone()
    };
    // A terminal entry carries only an id: this client runs no terminals.
    let body = call.content.iter().filter_map(|content| match content {
        ToolContent::Terminal(_) => None,
        ToolContent::Text(text) => {
            let lines: Vec<&str> = text.lines().collect();
            let shown = lines[lines.len().saturating_sub(TOOL_LINES)..].join("\n");
            Some(
                div()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(11.))
                    .text_color(ui::muted())
                    .whitespace_normal()
                    .child(shown)
                    .into_any_element(),
            )
        }
        ToolContent::Diff { path, old, new } => {
            let (removed, added) = diff_counts(old.as_deref(), new);
            let row = h_flex()
                .gap_2()
                .text_xs()
                .child(
                    Icon::new(IconName::FileText)
                        .xsmall()
                        .text_color(ui::muted()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(ui::mono())
                        .text_color(ui::fg())
                        .child(path.clone()),
                )
                .child(div().text_color(ui::success()).child(format!("+{added}")))
                .child(div().text_color(ui::danger()).child(format!("-{removed}")));
            Some(row.into_any_element())
        }
    });
    v_flex()
        .id(("acp-tool", ix))
        .px_3()
        .py_2()
        .gap_1p5()
        .rounded_lg()
        .border_1()
        .border_color(ui::border())
        .child(
            h_flex()
                .gap_2()
                .child(Icon::new(icon).xsmall().text_color(color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(ui::fg())
                        .child(title),
                )
                .when(!call.kind.is_empty(), |d| {
                    d.child(ui::chip(call.kind.clone(), ui::muted()).flex_shrink_0())
                }),
        )
        .children(body)
        .into_any_element()
}

/// How much of the context window is used, in percent, at most 100.
pub(super) fn usage_percent(used: u64, size: u64) -> u64 {
    let percent = u128::from(used) * 100 / u128::from(size.max(1));
    percent.min(100) as u64
}

/// Lines only in the old text and only in the new one, each line counted
/// as often as it appears; an approximation that ignores order, enough for
/// a card's counts.
pub(super) fn diff_counts(old: Option<&str>, new: &str) -> (usize, usize) {
    let mut seen: std::collections::HashMap<&str, isize> = std::collections::HashMap::new();
    for line in old.unwrap_or_default().lines() {
        *seen.entry(line).or_default() -= 1;
    }
    for line in new.lines() {
        *seen.entry(line).or_default() += 1;
    }
    seen.values().fold((0, 0), |(removed, added), &n| {
        (removed + (-n).max(0) as usize, added + n.max(0) as usize)
    })
}

/// The agent's plan, one line per step with its status.
fn plan_card(plan: &[PlanEntry], cx: &App) -> AnyElement {
    v_flex()
        .px_3()
        .py_2()
        .gap_1()
        .rounded_lg()
        .bg(ui::surface())
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ui::muted())
                .child(language::text(cx, "acp.plan")),
        )
        .children(plan.iter().map(|step| {
            let (icon, color) = match step.status.as_str() {
                "completed" => (IconName::CircleCheck, ui::success()),
                "in_progress" => (IconName::LoaderCircle, ui::accent()),
                _ => (IconName::Square, ui::faint()),
            };
            h_flex()
                .gap_2()
                .text_sm()
                .child(Icon::new(icon).xsmall().text_color(color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(ui::fg())
                        .child(step.content.clone()),
                )
        }))
        .into_any_element()
}

impl Render for AcpView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shared::diagnostics::render("AcpView");
        self.sync_markdown(cx);
        let ready = self.status == Status::Ready;
        let show_transcript = ready || !self.chat.entries.is_empty();
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .child(self.render_header(cx))
            .when(show_transcript, |d| d.child(self.render_transcript(cx)))
            .children(self.render_status(cx))
            .when(ready, |d| {
                d.children(self.render_permission(cx))
                    .child(self.render_composer(cx))
            })
    }
}
