//! LAYER: Interface
//! BigO: O(n^2) score:1
//! keywords: [BitMascot, Avatar, Bubble, SettingsPanel]
//! GOAL: Draw Bit's avatar, bubble and settings panel over the conversation.
//! Bit drawn over the conversation (design/bit 01-summary, 02-states and
//! 03-provider): the 76 px avatar with its state dot, dragged anywhere
//! inside the conversation; the bubble with its three lines and its footer
//! (model · latency · cost); and the "Configure Bit" panel. Sizes are the
//! mockups' at 100 % interface size; the dragged position stays in pixels.

use gentle_core::bit::{self, Age, Area, FormError, Position, Reasoning, Refresh, Snapshot, State};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::state::{BitMascot, DEFAULT_POS, Form};
use crate::shared::button::ActionButton;
use crate::shared::language;
use crate::shared::ui::{self, ScrollArea as _};

const AVATAR: f32 = 76.;
const FACE: f32 = 56.;
const DOT: f32 = 18.;
const BUBBLE_W: f32 = 268.;
/// About the bubble's height with three two-line rows, to tell whether it
/// fits under the avatar.
const BUBBLE_H: f32 = 240.;
/// Below this the bubble doesn't open: only the avatar and its dot show.
const BUBBLE_MIN: f32 = 200.;
const PANEL_W: f32 = 440.;
/// With the behavior field; a shorter conversation scrolls the panel's body.
const PANEL_H: f32 = 620.;

/// What a drag of the avatar carries.
#[derive(Clone)]
struct BitDrag;

/// `px_at_100` at the interface size in use, px.
fn scaled(px_at_100: f32, window: &Window) -> f32 {
    f32::from(rems(px_at_100 / 16.).to_pixels(window.rem_size()))
}

/// The conversation's measured size.
pub(super) fn area_of(bounds: Bounds<Pixels>) -> Area {
    Area {
        width: f32::from(bounds.size.width),
        height: f32::from(bounds.size.height),
    }
}

/// Each state's body and eyes (`assets/bit`) and the dot's color.
fn look(state: State) -> (&'static str, &'static str, Hsla) {
    match state {
        State::Green => ("bit/bit-body.svg", "bit/bit-eyes.svg", ui::success()),
        State::Working => ("bit/bit-body.svg", "bit/bit-eyes.svg", ui::accent()),
        State::Waiting => (
            "bit/bit-body-waiting.svg",
            "bit/bit-eyes-up.svg",
            ui::warning(),
        ),
        State::Failed => (
            "bit/bit-body-failed.svg",
            "bit/bit-eyes-x.svg",
            ui::danger(),
        ),
        State::Idle => (
            "bit/bit-body-idle.svg",
            "bit/bit-eyes-closed.svg",
            ui::muted(),
        ),
    }
}

/// How far the eyes glance to each side while Bit works, of the face's width.
const GLANCE: f32 = 3.5 / 52.;

/// Bit's face, `size` rem square: the body in its state's colors and the eyes
/// in the theme's ink; while working the eyes glance left and right.
fn face(state: State, size: f32, id: &'static str) -> impl IntoElement {
    let (body, eyes, _) = look(state);
    let eyes = svg()
        .path(eyes)
        .absolute()
        .top_0()
        .left_0()
        .size(rems(size))
        .text_color(ui::fg());
    div()
        .relative()
        .size(rems(size))
        .flex_none()
        .child(img(body).size(rems(size)))
        .child(if state == State::Working {
            eyes.with_animation(
                id,
                Animation::new(std::time::Duration::from_secs(4)).repeat(),
                |el, t| el.left(relative(glance(t))),
            )
            .into_any_element()
        } else {
            eyes.into_any_element()
        })
}

/// The eyes' offset at `t` of the 4 s loop: still, left, still, right, still.
fn glance(t: f32) -> f32 {
    let ease = |x: f32| x * x * (3. - 2. * x);
    let ramp = |from: f32, to: f32| ease(((t - from) / (to - from)).clamp(0., 1.));
    GLANCE * (-ramp(0.15, 0.25) + ramp(0.40, 0.55) * 2. - ramp(0.70, 0.85))
}

fn state_text(state: State, cx: &App) -> String {
    match state {
        State::Green => language::text(cx, "bit.state.green"),
        State::Working => language::text(cx, "bit.state.working"),
        State::Waiting => language::text(cx, "bit.state.waiting"),
        State::Failed => language::text(cx, "bit.state.failed"),
        State::Idle => language::text(cx, "bit.state.idle"),
    }
}

fn refresh_text(refresh: Refresh, cx: &App) -> String {
    match refresh {
        Refresh::Todos => language::text(cx, "bit.panel.refresh.todos"),
        Refresh::TodosAndCommands => language::text(cx, "bit.panel.refresh.todos_and_commands"),
        Refresh::Manual => language::text(cx, "bit.panel.refresh.manual"),
    }
}

fn reasoning_text(reasoning: Reasoning, cx: &App) -> String {
    match reasoning {
        Reasoning::Minimal => language::text(cx, "bit.panel.reasoning.minimal"),
        Reasoning::Low => language::text(cx, "bit.panel.reasoning.low"),
        Reasoning::Medium => language::text(cx, "bit.panel.reasoning.medium"),
        Reasoning::High => language::text(cx, "bit.panel.reasoning.high"),
    }
}

fn age_text(age: Age, cx: &App) -> String {
    let (key, n) = match age {
        Age::JustNow => return language::text(cx, "bit.age.just_now"),
        Age::Seconds(n) => (language::text(cx, "bit.age.seconds"), n),
        Age::Minutes(n) => (language::text(cx, "bit.age.minutes"), n),
        Age::Hours(n) => (language::text(cx, "bit.age.hours"), n),
        Age::Days(n) => (language::text(cx, "bit.age.days"), n),
    };
    key.replace("{n}", &n.to_string())
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0., |d| d.as_millis() as f64)
}

fn tip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| ui::tooltip(text.clone()).build(window, cx)
}

/// A labeled line of the bubble: a tinted tile with its icon, the label and
/// the text.
fn line(icon: IconName, color: Hsla, label: String, text: String) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap_2()
        .px_3p5()
        .pb_2p5()
        .child(
            div()
                .mt(px(1.))
                .size(rems(DOT / 16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .bg(color.opacity(0.15))
                .text_color(color)
                .child(Icon::new(icon).xsmall()),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(ui::section_label(label))
                .when(!text.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(rems(13. / 16.))
                            .text_color(ui::fg())
                            .child(text),
                    )
                }),
        )
}

impl BitMascot {
    fn render_avatar(
        &self,
        snapshot: &Snapshot,
        pos: Position,
        avatar: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (_, _, tone) = look(snapshot.state);
        let grab = self.grab.clone();
        div()
            .id("bit-avatar")
            .debug_selector(|| "bit-avatar".into())
            .absolute()
            .left(px(pos.left))
            .top(px(pos.top))
            .size(px(avatar))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(ui::popover_bg())
            .border_1()
            .border_color(ui::border_strong().opacity(0.8))
            .shadow_lg()
            .cursor_pointer()
            .occlude()
            .tooltip(tip(state_text(snapshot.state, cx)))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)))
            .on_drag(BitDrag, move |_, offset, _, cx| {
                grab.set(offset);
                cx.new(|_| EmptyView)
            })
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<BitDrag>, _, cx| {
                    this.drag_to(event.event.position, avatar, cx);
                }),
            )
            .child(face(snapshot.state, FACE / 16., "bit-avatar-eyes"))
            .child(
                div()
                    .absolute()
                    .top(px(-2.))
                    .right(px(-2.))
                    .size(rems(DOT / 16.))
                    .rounded_full()
                    .border(px(3.))
                    .border_color(ui::popover_bg())
                    .bg(tone),
            )
    }

    fn render_bubble(
        &self,
        snapshot: &Snapshot,
        pos: Position,
        avatar: f32,
        bounds: Area,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let size = Area {
            width: scaled(BUBBLE_W, window),
            height: scaled(BUBBLE_H, window),
        };
        let place = bit::place_bubble(pos, avatar, size, scaled(BUBBLE_MIN, window), bounds)?;
        let summarizing = self.summarizing();
        let sub = if summarizing {
            language::text(cx, "bit.bubble.summarizing")
        } else {
            let label = language::text(cx, "bit.bubble.summary");
            match snapshot.updated_at {
                Some(at) => format!("{label} · {}", age_text(bit::age(at, now_ms()), cx)),
                None => label,
            }
        };
        let header = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .pl_3p5()
            .pr_2()
            .pt_2()
            .pb_1p5()
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(language::text(cx, "bit.name")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(ui::mono())
                    .text_xs()
                    .text_color(ui::muted())
                    .child(sub),
            )
            .child(
                ActionButton::new("bit-refresh")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::RefreshCw))
                    .tooltip(language::text(cx, "bit.bubble.refresh"))
                    .loading(summarizing)
                    .debug_selector(|| "bit-refresh".into())
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                ActionButton::new("bit-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "bit.bubble.hide"))
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            );
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some(error) = &snapshot.error {
            let label = if snapshot.state == State::Failed {
                language::text(cx, "bit.bubble.what_failed")
            } else {
                language::text(cx, "bit.bubble.last_failed")
            };
            rows.push(
                line(IconName::CircleX, ui::danger(), label, error.clone()).into_any_element(),
            );
        }
        match &snapshot.summary {
            Some(summary) => {
                for (icon, color, label, text) in [
                    (
                        IconName::Activity,
                        ui::success(),
                        language::text(cx, "bit.bubble.progress"),
                        &summary.progress,
                    ),
                    (
                        IconName::ListTodo,
                        ui::accent(),
                        language::text(cx, "bit.bubble.task"),
                        &summary.task,
                    ),
                    (
                        IconName::ChevronRight,
                        ui::info(),
                        language::text(cx, "bit.bubble.next"),
                        &summary.next,
                    ),
                ] {
                    rows.push(line(icon, color, label, text.clone()).into_any_element());
                }
            }
            None => {
                let (title, about) = if summarizing {
                    (
                        language::text(cx, "bit.bubble.summarizing"),
                        language::text(cx, "bit.bubble.reading"),
                    )
                } else if snapshot.state == State::Idle {
                    (
                        language::text(cx, "bit.bubble.empty"),
                        language::text(cx, "bit.bubble.asleep"),
                    )
                } else if snapshot.settings.refresh == Refresh::Manual {
                    (
                        language::text(cx, "bit.bubble.empty"),
                        language::text(cx, "bit.bubble.press_refresh"),
                    )
                } else {
                    (
                        language::text(cx, "bit.bubble.empty"),
                        language::text(cx, "bit.bubble.writes_on_change"),
                    )
                };
                rows.push(
                    v_flex()
                        .px_3p5()
                        .pb_2p5()
                        .gap_0p5()
                        .child(div().text_sm().text_color(ui::fg()).child(title))
                        .child(div().text_xs().text_color(ui::muted()).child(about))
                        .into_any_element(),
                );
            }
        }
        if snapshot.cap_reached {
            let notice = language::text(cx, "bit.bubble.cap_reached")
                .replace("{spent}", &bit::usd(snapshot.spent_today_usd))
                .replace("{cap}", &bit::usd(snapshot.settings.daily_cap_usd));
            rows.push(
                div()
                    .mx_3p5()
                    .mb_2p5()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .bg(ui::warning().opacity(0.12))
                    .text_xs()
                    .text_color(ui::warning())
                    .child(notice)
                    .into_any_element(),
            );
        }
        if let Some(note) = &self.note {
            rows.push(
                div()
                    .px_3p5()
                    .pb_2p5()
                    .text_xs()
                    .text_color(ui::danger())
                    .child(note.clone())
                    .into_any_element(),
            );
        }
        let parts = bit::footer(snapshot);
        let footer = h_flex()
            .w_full()
            .items_center()
            .gap_1p5()
            .pl_3p5()
            .pr_2()
            .py_1p5()
            .border_t_1()
            .border_color(ui::border())
            .font_family(ui::mono())
            .text_xs()
            .text_color(ui::muted())
            .whitespace_nowrap()
            .when_some(parts.first().cloned(), |d, first| {
                d.child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .overflow_hidden()
                        .when(snapshot.model.is_some(), |d| {
                            d.child(Icon::new(IconName::Zap).xsmall())
                        })
                        .child(div().min_w_0().truncate().child(first)),
                )
            })
            .children(
                parts
                    .into_iter()
                    .skip(1)
                    .flat_map(|part| [div().flex_none().child("·"), div().flex_none().child(part)]),
            )
            .child(div().flex_1())
            .child(
                ActionButton::new("bit-gear")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Settings))
                    .tooltip(language::text(cx, "bit.panel.title"))
                    .debug_selector(|| "bit-gear".into())
                    .on_click(cx.listener(|this, _, window, cx| this.open_panel(window, cx))),
            );
        let card = ui::island(cx)
            .id("bit-bubble")
            .debug_selector(|| "bit-bubble".into())
            .absolute()
            .left(px(place.left))
            .w(px(place.width))
            .max_h(px(bounds.height - 2. * bit::MARGIN))
            .occlude()
            .child(header)
            .children(rows)
            .child(footer);
        let card = if place.above {
            card.bottom(px(bounds.height - pos.top + bit::GAP))
        } else {
            card.top(px(pos.top + avatar + bit::GAP))
        };
        Some(card.into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_panel(
        &self,
        snapshot: &Snapshot,
        form: &Form,
        pos: Position,
        avatar: f32,
        bounds: Area,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = scaled(PANEL_W, window).min(bounds.width - 2. * bit::MARGIN);
        let height = scaled(PANEL_H, window).min(bounds.height - 2. * bit::MARGIN);
        let at = bit::place_panel(pos, avatar, Area { width, height }, bounds);
        let chosen = if form.auto {
            snapshot.auto_provider().map(|p| p.id.as_str())
        } else {
            form.model.as_deref()
        };
        let head = h_flex()
            .w_full()
            .items_center()
            .gap_2p5()
            .px_4()
            .pt_3p5()
            .pb_2p5()
            .child(
                div()
                    .size(rems(40. / 16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_xl()
                    .bg(ui::surface())
                    .child(face(snapshot.state, 28. / 16., "bit-panel-eyes")),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(language::text(cx, "bit.panel.title")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(language::text(cx, "bit.panel.subtitle")),
                    ),
            )
            .child(
                ActionButton::new("bit-panel-close")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::X))
                    .tooltip(language::text(cx, "bit.panel.cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
            );
        let auto_label = bit::auto_label(snapshot)
            .map(|label| language::text(cx, "bit.panel.auto_picks").replace("{model}", &label))
            .unwrap_or_else(|| language::text(cx, "bit.panel.auto_none"));
        let auto_row = ui::option_row("bit-auto", form.auto)
            .on_click(cx.listener(|this, _, _, cx| this.pick_auto(cx)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(language::text(cx, "bit.panel.auto")))
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(ui::muted())
                            .child(auto_label),
                    ),
            )
            .when(form.auto, |d| {
                d.child(Icon::new(IconName::Check).xsmall().text_color(ui::accent()))
            });
        let column = |text: String| {
            div()
                .w(rems(64. / 16.))
                .flex_none()
                .flex()
                .justify_end()
                .child(ui::section_label(text))
        };
        let table_head = h_flex()
            .w_full()
            .px_3()
            .pt_2()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(ui::section_label(language::text(cx, "bit.panel.provider"))),
            )
            .child(column(language::text(cx, "bit.panel.price")))
            .child(column(language::text(cx, "bit.panel.latency")));
        let free = language::text(cx, "bit.panel.free");
        let unknown = language::text(cx, "bit.panel.unknown");
        let auto_chip = language::text(cx, "bit.panel.auto_chip");
        let cell = |text: String| {
            div()
                .w(rems(64. / 16.))
                .flex_none()
                .flex()
                .justify_end()
                .font_family(ui::mono())
                .text_xs()
                .text_color(ui::muted())
                .child(text)
        };
        let rows: Vec<AnyElement> = snapshot
            .providers
            .iter()
            .enumerate()
            .map(|(i, provider)| {
                let price = match provider.cost_per_1m {
                    Some(cost) => bit::per_million(cost).unwrap_or_else(|| free.clone()),
                    None => unknown.clone(),
                };
                let latency = provider
                    .latency_ms
                    .map_or_else(|| unknown.clone(), bit::latency);
                let id = provider.id.clone();
                ui::option_row(("bit-provider", i), chosen == Some(provider.id.as_str()))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_model(id.clone(), cx)))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .child(provider.title().to_string()),
                                    )
                                    .when(provider.auto, |d| {
                                        d.child(
                                            ui::chip(auto_chip.clone(), ui::accent()).flex_none(),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(ui::mono())
                                    .text_xs()
                                    .text_color(ui::muted())
                                    .child(provider.model_title().to_string()),
                            ),
                    )
                    .child(cell(price))
                    .child(cell(latency))
                    .into_any_element()
            })
            .collect();
        let providers = if rows.is_empty() {
            div()
                .px_3()
                .py_2()
                .text_xs()
                .text_color(ui::muted())
                .child(language::text(cx, "bit.panel.no_providers"))
                .into_any_element()
        } else {
            v_flex().w_full().children(rows).into_any_element()
        };
        let labels: Vec<String> = Refresh::ALL.iter().map(|r| refresh_text(*r, cx)).collect();
        let current = Refresh::ALL.iter().position(|r| *r == form.refresh);
        let weak = cx.entity().downgrade();
        let refresh = ui::segmented(
            "bit-refresh-mode",
            language::text(cx, "bit.panel.refresh"),
            &labels,
            current,
            move |index, _, cx| {
                let _ = weak.update(cx, |this, cx| this.pick_refresh(Refresh::ALL[*index], cx));
            },
        );
        let reasoning_labels: Vec<String> = Reasoning::ALL
            .iter()
            .map(|r| reasoning_text(*r, cx))
            .collect();
        let reasoning_current = Reasoning::ALL.iter().position(|r| *r == form.reasoning);
        let weak = cx.entity().downgrade();
        let reasoning = ui::segmented(
            "bit-reasoning-level",
            language::text(cx, "bit.panel.reasoning"),
            &reasoning_labels,
            reasoning_current,
            move |index, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.pick_reasoning(Reasoning::ALL[*index], cx)
                });
            },
        );
        let error = form.error.map(|error| match error {
            FormError::Cap => language::text(cx, "bit.panel.cap_error"),
            FormError::NoModel => language::text(cx, "bit.panel.model_error"),
            FormError::Behavior => language::text(cx, "bit.panel.behavior_error")
                .replace("{max}", &bit::BEHAVIOR_MAX_CHARS.to_string()),
        });
        let too_long = self.behavior_too_long(cx);
        let behavior = form.behavior.as_ref().map(|field| {
            let counter = format!(
                "{} / {}",
                bit::behavior_chars(&field.read(cx).value()),
                bit::BEHAVIOR_MAX_CHARS
            );
            let tone = if too_long { ui::danger() } else { ui::muted() };
            v_flex()
                .w_full()
                .gap_1p5()
                .child(div().h(rems(4. / 16.)))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(ui::section_label(language::text(cx, "bit.panel.behavior"))),
                        )
                        .child(
                            ActionButton::new("bit-behavior-reset")
                                .ghost()
                                .xsmall()
                                .label(language::text(cx, "bit.panel.behavior_reset"))
                                .debug_selector(|| "bit-behavior-reset".into())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_behavior(window, cx)
                                })),
                        ),
                )
                .child(
                    div()
                        .id("bit-behavior")
                        .debug_selector(|| "bit-behavior".into())
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(ui::well())
                        .border_1()
                        .border_color(if too_long { ui::danger() } else { ui::input() })
                        .text_size(rems(12.5 / 16.))
                        .child(Textarea::new(field).appearance(false).small()),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(ui::muted())
                                .child(language::text(cx, "bit.panel.behavior_hint")),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_family(ui::mono())
                                .text_xs()
                                .text_color(tone)
                                .child(counter),
                        ),
                )
        });
        let settings = v_flex()
            .w_full()
            .gap_1p5()
            .px_4()
            .pt_3()
            .pb_3()
            .child(ui::section_label(language::text(cx, "bit.panel.refresh")))
            .child(refresh)
            .child(div().h(rems(4. / 16.)))
            .child(ui::section_label(language::text(cx, "bit.panel.reasoning")))
            .child(reasoning)
            .child(div().h(rems(4. / 16.)))
            .child(ui::section_label(language::text(cx, "bit.panel.cap")))
            .child(
                ui::field()
                    .w(rems(140. / 16.))
                    .child(div().text_color(ui::muted()).child("$"))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&form.cap).appearance(false).small()),
                    ),
            )
            .children(behavior)
            .children(
                error
                    .or_else(|| self.note.clone())
                    .map(|text| div().text_xs().text_color(ui::danger()).child(text)),
            );
        let body = v_flex()
            .id("bit-panel-body")
            .flex_1()
            .min_h_0()
            .w_full()
            .scroll_y()
            .child(v_flex().w_full().px_1p5().child(auto_row))
            .child(table_head)
            .child(v_flex().w_full().px_1p5().pt_1().child(providers))
            .child(settings);
        let footer = h_flex()
            .w_full()
            .flex_none()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(ui::border())
            .child(Icon::new(IconName::Eye).xsmall().text_color(ui::muted()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(ui::muted())
                    .child(language::text(cx, "bit.panel.privacy")),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .child(
                        ActionButton::new("bit-cancel")
                            .small()
                            .label(language::text(cx, "bit.panel.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.close_panel(cx))),
                    )
                    .child(
                        ActionButton::new("bit-save")
                            .primary()
                            .small()
                            .label(language::text(cx, "bit.panel.save"))
                            .loading(self.saving)
                            .disabled(too_long)
                            .debug_selector(|| "bit-save".into())
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            );
        ui::island(cx)
            .absolute()
            .left(px(at.left))
            .top(px(at.top))
            .w(px(width))
            .max_h(px(height))
            .flex()
            .flex_col()
            .occlude()
            .child(head)
            .child(body)
            .child(footer)
            .into_any_element()
    }
}

impl Render for BitMascot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().absolute().top_0().left_0().size_full();
        let Some(snapshot) = self.snapshot.clone() else {
            return root;
        };
        let avatar = scaled(AVATAR, window);
        let bounds = self.area.get().map(area_of);
        let pos = self.pos.unwrap_or(DEFAULT_POS);
        let pos = bounds.map_or(pos, |b| bit::clamp_position(pos, avatar, b));
        let measured = self.area.clone();
        let me = cx.entity_id();
        let bubble = bounds
            .filter(|_| self.open && self.panel.is_none())
            .and_then(|b| self.render_bubble(&snapshot, pos, avatar, b, window, cx));
        let panel = bounds
            .zip(self.panel.as_ref())
            .map(|(b, form)| self.render_panel(&snapshot, form, pos, avatar, b, window, cx));
        root.child(
            canvas(
                move |bounds, _, cx| {
                    let before = measured.replace(Some(bounds));
                    if before.map(|b| b.size) != Some(bounds.size) {
                        cx.notify(me);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .children(bubble)
        .children(panel)
        .child(self.render_avatar(&snapshot, pos, avatar, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{GLANCE, State, glance, look};
    use crate::shared::assets::AppAssets;
    use gpui_kit::AssetSource as _;

    #[test]
    fn every_state_has_a_body_and_eyes_in_the_assets() {
        for state in [
            State::Green,
            State::Working,
            State::Waiting,
            State::Failed,
            State::Idle,
        ] {
            let (body, eyes, _) = look(state);
            for path in [body, eyes] {
                assert!(AppAssets.load(path).unwrap().is_some(), "{path}");
            }
        }
    }

    #[test]
    fn the_eyes_glance_left_then_right_then_rest() {
        for (t, at) in [(0., 0.), (0.3, -GLANCE), (0.6, GLANCE), (0.9, 0.), (1., 0.)] {
            assert!((glance(t) - at).abs() < 1e-6, "{t}: {}", glance(t));
        }
    }
}
