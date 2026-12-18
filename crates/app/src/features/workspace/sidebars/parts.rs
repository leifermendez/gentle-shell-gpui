//! Expanded navigator: search, workspace groups, session rows and actions.

use super::super::badge::navigator_avatar;
use super::super::menu::WorkspaceMenuSource;
use super::*;
use crate::shared::language;

/// A row, as tall as a Files tree row.
pub(super) const ROW: f32 = 26.;
/// The indent for single-line entries beneath a group.
pub(super) const INDENT: f32 = 22.;

/// Single-line entries beneath groups (split panes, machines and bots).
pub(super) fn single_row(row: Stateful<Div>) -> Stateful<Div> {
    row.flex_none().h(rems(32. / 16.)).rounded(rems(8. / 16.))
}

pub(super) fn section_label(label: impl Into<SharedString>) -> Div {
    ui::section_label(label)
        .min_w_0()
        .truncate()
        .font_family(ui::mono())
        .font_weight(FontWeight::MEDIUM)
        .text_size(rems(11. / 16.))
        .text_color(ui::muted())
}

fn subtitle(text: String, color: Hsla) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(rems(12. / 16.))
        .line_height(rems(1.))
        .text_color(color)
        .child(text)
}

impl Workspace {
    /// The navigator's own compact/expand control, mirroring the right rail.
    pub(super) fn sidebar_compact_button(
        &self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        h_flex()
            .id("workspace-sidebar-compact-toggle")
            .size(rems(34. / 16.))
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(rems(8. / 16.))
            .cursor_pointer()
            .text_color(ui::muted())
            .hover(|d| d.bg(ui::surface_hover()))
            .tooltip(move |window, cx| {
                Tooltip::new(ui::with_action_keys(
                    &language::text(
                        cx,
                        if compact {
                            "workspace.sidebar.expand"
                        } else {
                            "workspace.sidebar.compact"
                        },
                    ),
                    &ToggleCompactSidebar,
                    None,
                    cx,
                ))
                .build(window, cx)
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar_compact(cx)))
            .child(Icon::new(if compact {
                IconName::PanelLeftOpen
            } else {
                IconName::PanelLeftClose
            }))
    }

    /// The search field; it filters the tabs of every workspace.
    pub(super) fn sidebar_search(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .flex_none()
            .px_2()
            .pb_1p5()
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                this.close_sidebar_search(window, cx);
            }))
            .child(
                ui::field()
                    .flex_1()
                    .min_w_0()
                    .rounded(rems(8. / 16.))
                    // The field's own Cut/Copy/Paste menu is the only one.
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(Icon::new(IconName::Search).small().text_color(ui::faint()))
                    .child(Input::new(&self.tab_search).appearance(false).small()),
            )
    }

    /// Workspace `index`'s tabs that match the search.
    pub(super) fn visible_tabs(&self, index: usize, cx: &App) -> Vec<TabEntry> {
        let query = self.tab_search.read(cx).value().trim().to_lowercase();
        let mut tabs = self.sidebar_tabs(index, cx);
        if !query.is_empty() {
            let workspace_matches = self.spaces[index].name.to_lowercase().contains(&query);
            tabs.retain(|tab| {
                workspace_matches
                    || tab.title.to_lowercase().contains(&query)
                    || self.spaces[index].tabs[tab.index]
                        .leaves()
                        .iter()
                        .any(|id| self.pane_title(*id).to_lowercase().contains(&query))
                    || self.spaces[index].tabs[tab.index]
                        .state
                        .unbuilt()
                        .is_some_and(|saved| {
                            saved
                                .layout
                                .leaves()
                                .iter()
                                .any(|pane| saved_title(pane, cx).to_lowercase().contains(&query))
                        })
            });
        }
        tabs
    }

    pub(super) fn searching(&self, cx: &App) -> bool {
        !self.tab_search.read(cx).value().trim().is_empty()
    }

    fn close_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tab_list.search_open = false;
        self.tab_search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.focus_active(window, cx);
        cx.notify();
    }

    /// With just one workspace its controls fit beside the navigator tools.
    /// They stay reachable even when the timeline has scrolled away.
    pub(super) fn workspace_section(
        &self,
        space: Option<Stateful<Div>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.tab_list.search_open || self.searching(cx);
        h_flex()
            .px_2()
            .flex_none()
            .py_1p5()
            .gap_1()
            .child(div().flex_1().min_w_0().map(|d| match space {
                Some(row) => d.child(row),
                None => d.child(section_label(language::text(
                    cx,
                    "workspace.sidebar.workspaces",
                ))),
            }))
            .child(
                ActionButton::new("sidebar-tab-search")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(if open { IconName::X } else { IconName::Search }))
                    .tooltip(language::text(
                        cx,
                        if open {
                            "workspace.factory.close_search"
                        } else {
                            "workspace.tabs.search_placeholder"
                        },
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if open {
                            this.close_sidebar_search(window, cx);
                        } else {
                            this.tab_list.search_open = true;
                            this.tab_search
                                .update(cx, |state, cx| state.focus(window, cx));
                            cx.notify();
                        }
                    })),
            )
            .child(
                Self::new_workspace_button("sidebar-new-workspace", IconName::FolderPlus, cx)
                    .debug_selector(|| "sidebar-new-workspace".into()),
            )
            .child(self.sidebar_compact_button(false, cx))
    }

    /// The row a search with no match leaves, at `indent`.
    pub(super) fn quiet_row(text: String, indent: f32) -> Div {
        div()
            .flex_none()
            .h(rems(ROW / 16.))
            .flex()
            .items_center()
            .pl(rems((6. + indent) / 16.))
            .text_xs()
            .text_color(ui::faint())
            .child(text)
    }

    /// Put the live state on the second line, leaving the full first line
    /// to the title or its inline rename field.
    fn session_label(&self, tab: &TabEntry, cx: &mut Context<Self>) -> Div {
        let (_, tone, detail) = tab.status();
        let progress = tab
            .todo
            .as_ref()
            .filter(|_| crate::features::session::todo_style::tab_progress(cx));
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(3. / 16.))
            .py(rems(5. / 16.))
            .when(tab.shown, |d| {
                d.ml(rems(-4. / 16.))
                    .px_2p5()
                    .py_2()
                    .rounded_lg()
                    .bg(ui::blue_bg())
            })
            .child(
                h_flex()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(rems(18. / 16.))
                    .child(self.tab_title(tab, cx))
                    .when(tab.pinned, |d| {
                        d.child(Icon::new(IconName::Pin).xsmall().text_color(ui::muted()))
                    })
                    .when(tab.panes > 1, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(ui::muted())
                                .child(tab.panes.to_string()),
                        )
                    }),
            )
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .overflow_hidden()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .px_1p5()
                            .rounded(rems(4. / 16.))
                            .font_family(ui::mono())
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(ui::code_rems(10.))
                            .line_height(rems(1.))
                            .text_color(ui::blue_on())
                            .bg(ui::blue_bg())
                            .child(pane_kind_name(tab.kind, cx)),
                    )
                    .when_some(progress, |d, brief| {
                        let tip = brief.lines.clone();
                        d.child(
                            div()
                                .id(("sidebar-tab-todo", tab.id))
                                .min_w_0()
                                .truncate()
                                .font_family(ui::mono())
                                .text_size(ui::code_rems(11.))
                                .text_color(ui::fg())
                                .tooltip(move |window, cx| {
                                    Tooltip::new(tip.clone()).build(window, cx)
                                })
                                .child(brief.progress.label()),
                        )
                    })
                    .child(subtitle(language::text(cx, detail), tone)),
            )
    }

    /// Only the text block is blue, so the spine stays continuous.
    pub(super) fn tab_row(&self, tab: &TabEntry, last: bool, cx: &mut Context<Self>) -> AnyElement {
        let tip = tab.tooltip(cx);
        let selected = self.is_tab_selected(tab.space, tab.id);
        let (icon, tone, _) = tab.status();
        let id = tab.id;
        let close_tip: SharedString = format!(
            "{} \"{}\"",
            language::text(cx, "workspace.tabs.close_tip.prefix"),
            tab.title
        )
        .into();
        let row = h_flex()
            .id(SharedString::from(format!(
                "sidebar-tab-{}-{}",
                tab.space, tab.index
            )))
            .group("sidebar-tab")
            .relative()
            .child(self.track_tab_row(tab.id, TabListKind::Accordion))
            .flex_none()
            .w_full()
            .min_w_0()
            .items_start()
            .gap_2p5()
            .rounded(rems(8. / 16.))
            .when(selected, |d| d.bg(ui::raised()))
            .when(self.is_tab_highlighted(tab.id), |d| {
                d.bg(ui::petal().opacity(0.18))
                    .child(self.reveal_highlight(tab.space))
            })
            .when(!tab.shown && !selected, |d| {
                d.hover(|s| s.bg(ui::surface_hover()))
            })
            .when(!self.popups_open(), |d| {
                d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .child(timeline::spine(false, last))
            .child(timeline::node(icon, tone))
            .child(self.session_label(tab, cx))
            .child(
                div()
                    .flex_none()
                    .mt(rems(if tab.shown { 10. } else { 8. } / 16.))
                    .min_w(rems(18. / 16.))
                    .max_w(rems(44. / 16.))
                    .truncate()
                    .text_right()
                    .font_family(ui::mono())
                    .text_size(ui::code_rems(11.))
                    .text_color(ui::muted())
                    .group_hover("sidebar-tab", |s| s.invisible())
                    .children(self.tab_age(id, cx)),
            )
            .child(
                div()
                    .id(("sidebar-close-tab", id))
                    .absolute()
                    .right_0()
                    .top(rems(6. / 16.))
                    .size(rems(18. / 16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_md()
                    .text_color(ui::faint())
                    .invisible()
                    .group_hover("sidebar-tab", |s| s.visible())
                    // No `.occlude()`: it would stop the row from counting as
                    // hovered, hiding this button the moment the pointer
                    // reaches it. Mouse-down (either button) and click stop propagation.
                    .hover(|s| s.bg(ui::surface_hover()).text_color(ui::fg()))
                    .tooltip(move |window, cx| Tooltip::new(close_tip.clone()).build(window, cx))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab_by_id(id, window, cx);
                    }))
                    .child(Icon::new(IconName::X).xsmall()),
            );
        self.tab_row_behavior(row, tab, cx)
    }

    /// Individual panes under a split tab, including restored placeholders.
    pub(super) fn split_sidebar_rows(
        &self,
        entry: &TabEntry,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tab = &self.spaces[entry.space].tabs[entry.index];
        let space = entry.space;
        let tab_id = entry.id;
        let items: Vec<_> = match &tab.state {
            TabState::Built { tree, .. } => tree
                .leaves()
                .into_iter()
                .filter_map(|id| {
                    let pane = self.panes.get(&id)?;
                    Some((
                        Some(id),
                        pane.title.clone(),
                        pane.item.kind,
                        pane.running,
                        pane.needs_you,
                    ))
                })
                .collect(),
            TabState::Unbuilt(saved) => saved
                .layout
                .leaves()
                .iter()
                .map(|pane| (None, saved_title(pane, cx), pane.kind, false, false))
                .collect(),
        };
        items
            .into_iter()
            .enumerate()
            .map(|(index, (pane, title, kind, running, needs_you))| {
                let selected = entry.shown && pane.is_some() && pane == entry.pane;
                let tone = activity_color(running, needs_you);
                h_flex()
                    .id(SharedString::from(format!(
                        "sidebar-split-{tab_id}-{index}"
                    )))
                    .relative()
                    .pl(rems(30. / 16.))
                    .pr_2()
                    .gap_1p5()
                    .map(single_row)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(ui::raised()))
                    .hover(|d| d.bg(ui::surface_hover()))
                    .child(
                        Icon::new(kind.icon())
                            .small()
                            .text_color(tone.unwrap_or_else(ui::muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(ui::fg())
                            .child(title),
                    )
                    .when_some(tone, |d, color| d.child(status_light(Some(color))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(pane) = pane {
                            this.reveal_pane(pane, window, cx);
                        } else if let Some(tab_index) = this
                            .spaces
                            .get(space)
                            .and_then(|s| s.tabs.iter().position(|t| t.id == tab_id))
                        {
                            if let TabState::Unbuilt(saved) =
                                &mut this.spaces[space].tabs[tab_index].state
                            {
                                saved.focused = index;
                            }
                            this.spaces[space].active = tab_index;
                            this.switch_workspace(space, window, cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect()
    }

    /// A workspace row: `chevron` (open or closed) when it
    /// folds, its badge, name and activity dot. A right-click
    /// opens its menu. The chevron only folds the group; the name selects
    /// the workspace with one click. Dragging a row reorders workspaces.
    pub(super) fn space_row(
        &self,
        space: &SpaceEntry,
        chevron: Option<bool>,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tip = space.tooltip(cx);
        let index = space.index;
        let name = space.name.clone();
        h_flex()
            .id((id, space.index))
            .relative()
            .flex_none()
            .w_full()
            .h(rems(34. / 16.))
            .gap_1()
            .rounded(rems(8. / 16.))
            .cursor_pointer()
            .when(space.current && self.spaces.len() > 1, |d| {
                d.bg(ui::raised())
            })
            .hover(|d| d.bg(ui::surface_hover()))
            .when(!self.popups_open(), |d| {
                d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_workspace_menu(
                        index,
                        WorkspaceMenuSource::SidebarRow,
                        event.position,
                        window,
                        cx,
                    );
                }),
            )
            .when_some(chevron, |d, open| {
                d.child(
                    h_flex()
                        .id(("workspace-chevron", index))
                        .flex_none()
                        .h_full()
                        .px_1()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_sidebar_space(index, cx);
                        }))
                        .child(
                            Icon::new(if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .text_color(ui::faint()),
                        ),
                )
            })
            .child(
                h_flex()
                    .id(("workspace-select", index))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_1p5()
                    .when(
                        !self.renaming_workspace(index, WorkspaceMenuSource::SidebarRow),
                        |d| {
                            d.on_click(cx.listener(move |this, _, window, cx| {
                                this.select_workspace(index, window, cx)
                            }))
                        },
                    )
                    .when(self.spaces.len() > 1, |d| {
                        d.child(navigator_avatar(&space.mark, space.current))
                    })
                    .map(|d| {
                        if self.renaming_workspace(index, WorkspaceMenuSource::SidebarRow) {
                            d.child(self.workspace_rename_input(cx))
                        } else {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(rems(13. / 16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ui::fg())
                                    .child(space.name.clone()),
                            )
                        }
                    })
                    .when_some(space.dot(cx), |d, (color, _)| {
                        d.child(status_light(Some(color)))
                    }),
            )
            .child(
                h_flex()
                    .id(("workspace-new-session", index))
                    .flex_none()
                    .size(rems(22. / 16.))
                    .justify_center()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(ui::surface_hover()))
                    .when(!self.popups_open(), |d| {
                        d.tooltip(|window, cx| {
                            Tooltip::new(language::text(
                                cx,
                                "workspace.sidebar.new_agent_or_terminal",
                            ))
                            .build(window, cx)
                        })
                    })
                    // Open the workspace-owned menu directly. Do not combine
                    // a stopped mouse-down with Button's dropdown trigger.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_workspace_add_menu(index, event.position, window, cx);
                        }),
                    )
                    .child(Icon::new(IconName::Plus).xsmall().text_color(ui::muted())),
            )
            .on_drag(
                WorkspaceDrag {
                    index,
                    name: name.clone(),
                },
                |drag, _, _, cx| cx.new(|_| DragChip(drag.name.clone())),
            )
            .drag_over::<TabDrag>(|style, _, _, _| style.bg(ui::petal().opacity(0.18)))
            .on_drop(cx.listener(move |this, drag: &TabDrag, window, cx| {
                this.move_tab_to_workspace(drag.tab, index, window, cx);
            }))
            .drag_over::<PaneDrag>(|style, _, _, _| style.bg(ui::petal().opacity(0.18)))
            .on_drop(cx.listener(move |this, drag: &PaneDrag, window, cx| {
                this.drop_pane_on_workspace(drag.pane, index, window, cx);
            }))
            .drag_over::<WorkspaceDrag>(|style, _, _, _| style.bg(ui::petal().opacity(0.18)))
            .on_drop(cx.listener(move |this, drag: &WorkspaceDrag, window, cx| {
                this.move_workspace(drag.index, index, window, cx);
            }))
    }
}
