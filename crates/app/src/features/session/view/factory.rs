//! Native BBC report rows. The transcript owns the data and the virtual
//! list owns its projection; rendering never starts a tool or a new turn.

use super::*;
use gentle_core::bbc::{self, Action, Block as Part, Card, Cell, Tone};

const PREVIEW: usize = 5;

fn color(tone: Tone) -> Hsla {
    match tone {
        Tone::Normal => ui::fg(),
        Tone::Success => ui::success(),
        Tone::Warning => ui::warning(),
        Tone::Danger => ui::danger(),
        Tone::Info => ui::info(),
        Tone::Muted => ui::muted(),
    }
}

fn caption(text: &str) -> Div {
    div()
        .min_w_0()
        .text_size(rems(11.5 / 16.))
        .text_color(ui::muted())
        .child(text.to_owned())
}

fn heading(text: &str) -> Div {
    div()
        .min_w_0()
        .font_weight(FontWeight::MEDIUM)
        .text_color(ui::fg())
        .child(text.to_owned())
}

fn link(key: usize, url: &str) -> ActionButton {
    let url = url.to_owned();
    ActionButton::new(("bbc-link", key))
        .ghost()
        .xsmall()
        .icon(Icon::new(IconName::ExternalLink))
        .tooltip(url.clone())
        .on_click(move |_, _, cx| cx.open_url(&url))
}

fn value(cell: &Cell, key: usize) -> Div {
    h_flex()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .min_w_0()
                .text_color(color(cell.tone))
                .child(cell.text.clone()),
        )
        .when_some(cell.link.as_deref(), |d, url| d.child(link(key, url)))
}

/// Stacked cells keep their labels when a split or larger UI type leaves too
/// little room for a legible grid. The underlying table is unchanged.
fn table(key: usize, width: f32, columns: &[String], rows: &[Vec<Cell>]) -> Div {
    let stacked = width < columns.len() as f32 * 120.;
    v_flex()
        .w_full()
        .gap_1()
        .debug_selector(move || format!("bbc-table-{stacked}"))
        .when(!stacked, |d| {
            d.child(
                h_flex()
                    .gap_2()
                    .px_2()
                    .children(columns.iter().map(|label| caption(label).flex_1())),
            )
        })
        .children(rows.iter().enumerate().map(|(i, row)| {
            let line = if stacked {
                v_flex().gap_1()
            } else {
                h_flex().gap_2()
            };
            line.min_w_0()
                .p_2()
                .rounded_md()
                .when(i % 2 == 0, |d| d.bg(ui::well()))
                .children(row.iter().enumerate().map(|(j, cell)| {
                    let item = value(cell, key * 1024 + i * 16 + j);
                    if stacked {
                        v_flex().min_w_0().child(caption(&columns[j])).child(item)
                    } else {
                        item.flex_1()
                    }
                }))
        }))
}

impl SessionView {
    fn factory_toggle(&self, key: usize, label: String, cx: &mut Context<Self>) -> ActionButton {
        ActionButton::new(("bbc-fold", key))
            .ghost()
            .xsmall()
            .label(label)
            .debug_selector(move || format!("bbc-fold-{key}"))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(key, cx)))
    }

    fn factory_block(&self, key: usize, part: &Part, width: f32, cx: &mut Context<Self>) -> Div {
        let open = self.expanded.contains(&key);
        let limit = if open { usize::MAX } else { PREVIEW };
        let mut more = false;
        let body =
            match part {
                Part::Header(title, subtitle) => v_flex()
                    .gap_1()
                    .child(heading(title))
                    .when(!subtitle.is_empty(), |d| d.child(caption(subtitle))),
                Part::Stats(items) => {
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .children(items.iter().map(|(label, cell)| {
                            v_flex()
                                .min_w_0()
                                .max_w_full()
                                .gap_1()
                                .px_3()
                                .py_2()
                                .bg(ui::well())
                                .rounded_md()
                                .child(caption(label))
                                .child(
                                    heading(&cell.text)
                                        .text_size(rems(15. / 16.))
                                        .text_color(color(cell.tone)),
                                )
                        }))
                }
                Part::Table { columns, rows } => {
                    more = rows.len() > PREVIEW;
                    table(key, width, columns, &rows[..limit.min(rows.len())])
                }
                Part::List(items) => {
                    more = items.len() > PREVIEW;
                    v_flex()
                        .gap_2()
                        .children(items.iter().take(limit).enumerate().map(
                            |(i, (prefix, cell))| {
                                let line = if prefix == "•" {
                                    h_flex().items_start()
                                } else {
                                    v_flex()
                                };
                                line.min_w_0()
                                    .gap_1()
                                    .child(caption(prefix))
                                    .child(value(cell, key * 1024 + i))
                            },
                        ))
                }
                Part::Callout(title, cell) => v_flex()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .bg(color(cell.tone).opacity(0.09))
                    .when(!title.is_empty(), |d| {
                        d.child(heading(title).text_color(color(cell.tone)))
                    })
                    .child(cell.text.clone()),
                Part::Issue(cell, meta) => v_flex()
                    .gap_1()
                    .child(value(cell, key * 1024))
                    .when(!meta.is_empty(), |d| d.child(caption(meta))),
                Part::Progress {
                    label,
                    count,
                    fraction,
                } => v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .justify_between()
                            .child(heading(label))
                            .child(caption(count)),
                    )
                    .child(
                        div().w_full().h_1().rounded_full().bg(ui::well()).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(ui::accent())
                                .w(relative(*fraction)),
                        ),
                    ),
                Part::Code(lang, text) => v_flex()
                    .gap_1()
                    .when(!lang.is_empty(), |d| d.child(caption(lang)))
                    .child(self.code_well(
                        key,
                        text,
                        line_count(text),
                        false,
                        &BodyLines::default(),
                        cx,
                    )),
                Part::Plain(text) => div().child(text.clone()),
            };
        body.min_w_0().when(more, |d| {
            let label = if open {
                "bbc.card.less"
            } else {
                "bbc.card.more"
            };
            d.child(h_flex().child(self.factory_toggle(key, language::text(cx, label), cx)))
        })
    }

    fn factory_can_reply(&self, ix: usize, call: &str, cx: &App) -> bool {
        !self.is_remote()
            && !self.stoppable()
            && self.attachments.is_empty()
            && self.files.is_empty()
            && self.pasted.is_empty()
            && self.composer.read(cx).value().is_empty()
            && matches!(self.transcript.items.get(ix), Some(Item::Tool { call_id, status: ToolStatus::Done, details, .. })
                if call_id == call && details["bbcExit"].as_i64().unwrap_or(0) == 0)
            && !self.transcript.items[ix + 1..]
                .iter()
                .any(|i| matches!(i, Item::User { .. }) || bbc::document(i).is_some())
    }

    fn factory_actions(
        &self,
        ix: usize,
        call: &str,
        actions: &[Action],
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = self.factory_can_reply(ix, call, cx);
        let mut area = v_flex().gap_2();
        for (i, action) in actions.iter().enumerate() {
            let key = fold_key(ix, 100 + i, OUTPUT);
            match action {
                Action::Link { label, url } => {
                    area = area.child(h_flex().gap_2().child(heading(label)).child(link(key, url)));
                }
                Action::Reply {
                    question,
                    options,
                    danger,
                } => {
                    let mut buttons = h_flex().flex_wrap().gap_2();
                    for j in 0..options.len().max(1) {
                        let (label, draft) = match options.get(j) {
                            Some(answer) => (
                                answer.clone(),
                                language::text(cx, "bbc.card.reply")
                                    .replace("{question}", question)
                                    .replace("{answer}", answer),
                            ),
                            None => (
                                language::text(cx, "bbc.card.review"),
                                language::text(cx, "bbc.card.request")
                                    .replace("{question}", question),
                            ),
                        };
                        let id = call.to_owned();
                        buttons = buttons.child(
                            ActionButton::new(("bbc-pick", key * 16 + j))
                                .secondary()
                                .small()
                                .max_w_full()
                                .label(label)
                                .disabled(!enabled)
                                .tooltip(language::text(cx, "bbc.card.draft"))
                                .debug_selector(move || format!("bbc-pick-{ix}-{i}-{j}"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if !this.factory_can_reply(ix, &id, cx) {
                                        return;
                                    }
                                    this.set_composer_text(draft.clone(), draft.len(), window, cx);
                                    this.composer
                                        .update(cx, |state, cx| state.focus(window, cx));
                                    cx.notify();
                                })),
                        );
                    }
                    area = area
                        .child(heading(question).when(*danger, |d| d.text_color(ui::danger())))
                        .child(buttons);
                }
            }
        }
        area
    }

    pub(super) fn render_factory(
        &self,
        ix: usize,
        card: &Card,
        rem_size: Pixels,
        cx: &mut Context<Self>,
    ) -> Div {
        let Item::Tool {
            name,
            status,
            details,
            output,
            call_id,
            ..
        } = &self.transcript.items[ix]
        else {
            return div();
        };
        let cap = super::super::chat_width::cap(COMPOSER_MAX, cx);
        let width = f32::from(composer_width(self.pane_width.get(), rem_size, cap)) * 16.
            / f32::from(rem_size)
            - 32.;
        let title = if name == bbc::SUMMARY {
            "bbc.card.agent"
        } else {
            "bbc.card.cli"
        };
        let failed = *status == ToolStatus::Failed
            || details["bbcExit"].as_i64().is_some_and(|exit| exit != 0);
        let mut content = ui::card()
            .w_full()
            .min_w_0()
            .gap_3()
            .p_3()
            .overflow_hidden()
            .whitespace_normal()
            .text_size(rems(13. / 16.))
            .text_color(ui::fg())
            .debug_selector(move || format!("bbc-card-{ix}"))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(ui::chip(language::text(cx, title), ui::accent()))
                    .when(
                        name != bbc::SUMMARY && !card.title.starts_with("bbc "),
                        |d| d.child(caption(&card.command)),
                    )
                    .when(failed, |d| {
                        d.child(ui::chip(
                            language::text(cx, "bbc.report.error"),
                            ui::danger(),
                        ))
                    }),
            )
            .child(heading(&card.title).text_size(rems(15. / 16.)))
            .when(!card.context.is_empty(), |d| {
                d.child(caption(&card.context))
            });
        for (i, part) in card.blocks.iter().enumerate() {
            if matches!(part, Part::Header(title,sub) if *title == card.title && sub.is_empty()) {
                continue;
            }
            content =
                content.child(self.factory_block(fold_key(ix, i + 1, OUTPUT), part, width, cx));
        }
        if !card.actions.is_empty() {
            content = content.child(self.factory_actions(ix, call_id, &card.actions, cx));
        }
        if matches!(name.as_str(), "bash" | "powershell") && !output.is_empty() {
            let key = fold_key(ix, 0, INPUT);
            let open = self.expanded.contains(&key);
            let label = if open {
                "bbc.card.hide"
            } else {
                "bbc.card.original"
            };
            content = content
                .child(h_flex().child(self.factory_toggle(key, language::text(cx, label), cx)))
                .when(open, |d| {
                    d.child(self.code_well(
                        fold_key(ix, 0, OUTPUT),
                        output,
                        line_count(output),
                        false,
                        &BodyLines::default(),
                        cx,
                    ))
                });
        }
        content
    }
}
