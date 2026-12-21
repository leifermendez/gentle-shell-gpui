//! Accordion: every workspace is a group that opens in place, several at
//! once, with its tabs grouped by live status on a timeline.
//! A tab of another workspace opens it. While searching, every
//! workspace with a match opens. After its tabs come this machine's
//! sessions no tab holds whose folder is in it, detached; those in no
//! workspace's folder list after the workspaces.

use super::machines::Detached;
use super::timeline::Group;
use gentle_core::remote_machines::{Placement, THIS_MACHINE};

/// Tallest one workspace's tab list grows in the Accordion (at 100%)
/// while other workspaces are listed.
const GROUP_MAX_HEIGHT: f32 = 360.;
use super::*;
use crate::shared::language;
use gpui_kit::component::scroll::ScrollableElement as _;

impl Workspace {
    pub(in super::super) fn render_accordion_sidebar(
        &self,
        show_brand: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let searching = self.searching(cx);
        let single = self.spaces.len() == 1 && !searching;
        let mut footer_space = None;
        let mut list = v_flex()
            .id("accordion-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(rems(14. / 16.))
            .pb_2();
        list = self.tab_list_keys(list, cx);
        let query = self.tab_search.read(cx).value().trim().to_lowercase();
        let detached = self.detached_sessions(cx);
        let mut matches = 0;
        for mut space in self.sidebar_spaces(cx) {
            space.tabs = self.accordion_tab_count(space.index, cx);
            let tabs = self.accordion_tabs(space.index, cx);
            let named = space.name.to_lowercase().contains(&query);
            let sessions: Vec<&Detached> = detached
                .iter()
                .filter(|d| d.placement == Placement::Workspace(space.index))
                .filter(|d| !searching || named || d.at.title.to_lowercase().contains(&query))
                .collect();
            if searching && tabs.is_empty() && sessions.is_empty() && !named {
                continue;
            }
            matches += 1;
            let open = searching || self.sidebar_space_listed(space.index);
            let row = self.space_row(&space, Some(open), "accordion-space", cx);
            if single {
                footer_space = Some(row);
            } else {
                list = list.child(row);
            }
            if !open {
                continue;
            }
            // With other workspaces listed, a long one scrolls on its own so
            // the headings after it stay in reach.
            let bounded = !searching && self.spaces.len() > 1;
            let scroll = self.tab_list.group_scroll(space.index);
            let mut guide = v_flex()
                .id(("accordion-tabs", space.index))
                .track_scroll(&scroll)
                .when(bounded, |guide| {
                    guide
                        .max_h(rems(GROUP_MAX_HEIGHT / 16.))
                        .overflow_y_scroll()
                })
                .flex_none();
            if tabs.is_empty() && sessions.is_empty() {
                guide = guide.child(Self::quiet_row(
                    language::text(cx, "workspace.sidebar.no_sessions"),
                    22.,
                ));
            }
            // Commands belong to the active workspace only. Keep them out
            // of search results and above any completed tasks.
            let mut commands = !searching && space.current;
            let mut first = true;
            for group in tabs.chunk_by(|a, b| a.group() == b.group()) {
                let kind = group[0].group();
                if commands && kind == Group::Done {
                    guide = guide.child(Self::factory_commands(first, false, cx));
                    commands = false;
                    first = false;
                }
                guide = guide.child(timeline::heading(kind, group.len(), first, cx));
                first = false;
                for tab in group {
                    let last = !commands && tabs.last().is_some_and(|end| end.id == tab.id);
                    guide = guide.child(self.tab_row(tab, last, cx));
                    if tab.panes > 1 {
                        guide = guide.child(
                            v_flex()
                                .relative()
                                .flex_none()
                                .when(!last, |d| d.child(timeline::spine(false, false)))
                                .children(self.split_sidebar_rows(tab, cx)),
                        );
                    }
                }
            }
            if commands {
                guide = guide.child(Self::factory_commands(first, true, cx));
            }
            for session in sessions {
                guide = guide.child(self.detached_row(session, cx));
            }
            list = list.child(
                v_flex()
                    .relative()
                    .flex_none()
                    .child(guide)
                    .when(bounded, |d| d.vertical_scrollbar(&scroll)),
            );
        }
        let elsewhere = self.other_folders_group(&detached, cx);
        let machines = self.machines_section(cx);
        let bots = if self.tab_list.show_local_bots
            || machines.is_some()
            || crate::features::bots::machine(THIS_MACHINE, cx)
                .and_then(|m| m.bots.listed.as_ref())
                .is_some_and(|bots| !bots.is_empty())
        {
            self.bots_sidebar(THIS_MACHINE, &query, cx)
        } else {
            None
        };
        if searching && matches == 0 && elsewhere.is_none() && machines.is_none() && bots.is_none()
        {
            list = list.child(Self::quiet_row(
                language::text(cx, "workspace.sidebar.no_match"),
                0.,
            ));
        }
        list = list.children(elsewhere).children(bots).children(machines);
        v_flex()
            .size_full()
            .when(!show_brand, |d| d.pt_2())
            .when(show_brand, |d| {
                d.child(
                    h_flex()
                        .flex_none()
                        .h(rems(BRAND_HEIGHT / 16.))
                        .px(rems(14. / 16.))
                        .pb_1p5()
                        .gap_2()
                        .justify_between()
                        .child(div().min_w_0().child(ui::brand_lockup()))
                        .child(
                            h_flex()
                                .flex_none()
                                .h_5()
                                .px_2()
                                .rounded_full()
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(rems(10. / 16.))
                                .bg(ui::raised())
                                .text_color(ui::muted())
                                .child(language::text(cx, "workspace.factory.badge")),
                        ),
                )
            })
            .when(self.tab_list.search_open || searching, |d| {
                d.child(self.sidebar_search(cx))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list)
                    .vertical_scrollbar(&self.tab_list.scroll),
            )
            .child(self.workspace_section(footer_space, cx))
            .into_any_element()
    }

    /// How many tabs workspace `index` lists here, counted once: those
    /// following another machine's session and relay terminals list under
    /// Machines instead.
    pub(super) fn accordion_tab_count(&self, index: usize, cx: &App) -> usize {
        self.spaces[index]
            .tabs
            .iter()
            .filter(|tab| {
                self.tab_machine(&tab.state, cx).is_none()
                    && !self.tab_lists_under_machine(&tab.state, cx)
            })
            .count()
    }
}
