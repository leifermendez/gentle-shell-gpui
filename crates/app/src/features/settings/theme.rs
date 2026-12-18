//! Appearance's BBC themes, typography, Agent UI motion, typing and panel edges.

use crate::shared::button::ActionButton;
use gentle_core::appearance_preview::Grid;
use gentle_core::interface_size;
use gentle_core::panel_borders::PanelBorders;
use gentle_core::typing_kisses::TypingKisses;
use gpui_kit::assets::IconName;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::SettingsView;
use super::layout::{section, setting, stacked, switch};
use super::miniatures;
use super::previews::{Choice, Group, widen_note, with_summary};
use crate::shared::{backdrop, language, themes, ui};

/// What each kiss choice is called, as the catalog key of its label.
fn kisses_key(choice: TypingKisses) -> &'static str {
    match choice {
        TypingKisses::Auto => "settings.appearance.theme.typing_kisses_auto",
        TypingKisses::Off => "settings.toggle.off",
    }
}

/// One line next to the kiss choice, as the catalog key of its summary.
fn kisses_summary_key(choice: TypingKisses) -> &'static str {
    match choice {
        TypingKisses::Auto => "settings.appearance.theme.typing_kisses_summary_auto",
        TypingKisses::Off => "settings.appearance.theme.typing_kisses_summary_off",
    }
}

/// What each border choice is called, as the catalog key of its label.
fn borders_key(choice: PanelBorders) -> &'static str {
    match choice {
        PanelBorders::Off => "settings.toggle.off",
        PanelBorders::Theme => "settings.appearance.theme.panel_borders_theme",
        PanelBorders::Neutral => "settings.appearance.theme.panel_borders_neutral",
        PanelBorders::Custom => "settings.appearance.theme.panel_borders_custom",
    }
}

/// One line next to the border choice, as the catalog key of its summary.
fn borders_summary_key(choice: PanelBorders) -> &'static str {
    match choice {
        PanelBorders::Off => "settings.appearance.theme.panel_borders_summary_off",
        PanelBorders::Theme => "settings.appearance.theme.panel_borders_summary_theme",
        PanelBorders::Neutral => "settings.appearance.theme.panel_borders_summary_neutral",
        PanelBorders::Custom => "settings.appearance.theme.panel_borders_summary_custom",
    }
}

impl SettingsView {
    pub(super) fn effects_section(&self, cx: &mut Context<Self>) -> Div {
        let motion = backdrop::motion(cx);
        let labels = backdrop::Motion::ALL.map(|m| language::text(cx, m.label_key()));
        let summary = backdrop::power_note_key(cx).unwrap_or_else(|| motion.summary_key());
        section(
            IconName::Droplets,
            language::text(cx, "settings.appearance.theme.window_interface"),
        )
        .child(setting(
            language::text(cx, "settings.appearance.theme.agent_ui_motion"),
            Some(language::text(cx, summary).into()),
            ui::segmented(
                "agent-ui-motion",
                &labels,
                backdrop::Motion::ALL.iter().position(|m| *m == motion),
                cx.listener(|_, index: &usize, _, cx| {
                    backdrop::set_motion(backdrop::Motion::ALL[*index], cx);
                    cx.notify();
                }),
            )
            .max_w_full()
            .flex_wrap(),
        ))
        .child(setting(
            language::text(cx, "settings.appearance.theme.animate_unfocused"),
            Some(language::text(cx, "settings.appearance.theme.animate_unfocused_hint").into()),
            switch(
                "animate-unfocused",
                backdrop::animate_unfocused(cx),
                cx.listener(|_, on: &bool, _, cx| {
                    backdrop::set_animate_unfocused(*on, cx);
                    cx.notify();
                }),
            ),
        ))
        .child({
            let choice = crate::shared::kisses::typing(cx);
            let labels: Vec<String> = TypingKisses::ALL
                .iter()
                .map(|choice| language::text(cx, kisses_key(*choice)))
                .collect();
            setting(
                language::text(cx, "settings.appearance.theme.typing_kisses"),
                Some(language::text(cx, kisses_summary_key(choice)).into()),
                ui::segmented(
                    "typing-kisses",
                    &labels,
                    TypingKisses::ALL.iter().position(|c| *c == choice),
                    cx.listener(|_, index: &usize, _, cx| {
                        crate::shared::kisses::set_typing(TypingKisses::ALL[*index], cx);
                        cx.notify();
                    }),
                ),
            )
        })
        .child(self.panel_borders_row(cx))
        .when(Grid::QUAD.columns(self.preview_fit()).is_none(), |d| {
            d.child(widen_note(cx))
        })
    }

    /// Panel borders: a miniature of two panels per choice, each with the
    /// edge it draws, or the segmented control where they don't fit. Custom
    /// adds its color picker.
    fn panel_borders_row(&self, cx: &mut Context<Self>) -> Div {
        let choice = crate::shared::panel_borders::choice(cx);
        let selected = PanelBorders::ALL
            .iter()
            .position(|c| *c == choice)
            .unwrap_or_default();
        let labels: Vec<String> = PanelBorders::ALL
            .iter()
            .map(|choice| language::text(cx, borders_key(*choice)))
            .collect();
        let title = language::text(cx, "settings.appearance.theme.panel_borders");
        let picker = (choice == PanelBorders::Custom).then(|| {
            ColorPicker::new(&self.panel_border_color.picker)
                .small()
                .accessibility_label(language::text(
                    cx,
                    "settings.appearance.theme.panel_border_color",
                ))
        });
        let row = match Grid::QUAD.columns(self.preview_fit()) {
            Some(columns) => {
                let choices = PanelBorders::ALL
                    .iter()
                    .zip(labels)
                    .map(|(choice, label)| Choice {
                        label: label.into(),
                        thumb: miniatures::panel_borders(crate::shared::panel_borders::edge_of(
                            *choice, cx,
                        ))
                        .into_any_element(),
                    })
                    .collect();
                stacked(
                    title,
                    None,
                    with_summary(
                        self.choice_grid(
                            Group::PanelBorders,
                            columns,
                            choices,
                            Some(selected),
                            |index, _, cx| {
                                crate::shared::panel_borders::set(PanelBorders::ALL[index], cx)
                            },
                            cx,
                        ),
                        h_flex()
                            .gap_2()
                            .child(
                                self.choice_summary(
                                    Group::PanelBorders,
                                    selected,
                                    |index| borders_summary_key(PanelBorders::ALL[index]),
                                    cx,
                                )
                                .flex_1(),
                            )
                            .children(picker),
                    ),
                )
            }
            None => setting(
                title,
                Some(language::text(cx, borders_summary_key(choice)).into()),
                h_flex()
                    .gap_2()
                    .child(ui::segmented(
                        "panel-borders",
                        &labels,
                        Some(selected),
                        cx.listener(|_, index: &usize, _, cx| {
                            crate::shared::panel_borders::set(PanelBorders::ALL[*index], cx);
                            cx.notify();
                        }),
                    ))
                    .children(picker),
            ),
        };
        // Every row of a settings card has the card's width: this one
        // measures it for the page's miniatures.
        row.relative().child(self.measure_previews(cx))
    }

    /// Typography: the interface size, the Reading Desk and the fonts.
    pub(super) fn typography_section(&self, cx: &mut Context<Self>) -> Div {
        let size = cx.global::<themes::Themes>().interface_size;
        section(
            IconName::ALargeSmall,
            language::text(cx, "settings.appearance.theme.fonts"),
        )
        .child(interface_size_row(size, cx))
        // Above the rows, so a picker opening below never covers it.
        .child(self.reading_desk(cx))
        .children(self.fonts_rows(cx))
    }

    pub(super) fn themes_section(&self, cx: &mut Context<Self>) -> Div {
        let state = cx.global::<themes::Themes>();
        let selected = state.active;
        let choices = state
            .catalog
            .iter()
            .map(|theme| Choice {
                label: language::text(
                    cx,
                    if theme.light {
                        "settings.appearance.themes.bbc_light"
                    } else {
                        "settings.appearance.themes.bbc_dark"
                    },
                )
                .into(),
                thumb: h_flex()
                    .w_full()
                    .h(rems(4.))
                    .justify_center()
                    .bg(rgb(theme.bg))
                    .child(ui::brand_art(theme.light, true, 32.))
                    .into_any_element(),
            })
            .collect();
        // Stack the two marks when there isn't room for both captions.
        let columns = Grid::PAIR.columns(self.preview_fit()).unwrap_or(1);
        section(
            IconName::Sparkles,
            language::text(cx, "settings.appearance.theme.section"),
        )
        .child(
            self.choice_grid(
                Group::Themes,
                columns,
                choices,
                Some(selected),
                |index, _, cx| themes::select(index, cx),
                cx,
            )
            .debug_selector(|| "settings-active-theme".into())
            .relative()
            .child(self.measure_previews(cx)),
        )
        .child(self.brandkit(cx))
    }
}

/// Panel borders' custom color: the picker, seeded with the saved color
/// (else the theme's border, so a first pick starts from what Theme shows).
pub(super) struct PanelBorderColor {
    picker: Entity<ColorPickerState>,
    _change: Subscription,
}

impl PanelBorderColor {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let initial =
            crate::shared::panel_borders::custom_color(cx).unwrap_or_else(ui::border_strong);
        let picker = cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial));
        let change = cx.subscribe(&picker, |_, _, event: &ColorPickerEvent, cx| {
            let ColorPickerEvent::Change(Some(color)) = event else {
                return;
            };
            crate::shared::panel_borders::set_color(*color, cx);
            cx.notify();
        });
        Self {
            picker,
            _change: change,
        }
    }
}

/// Interface size: smaller and bigger a step at a time (also via the
/// command key's shortcuts), back to 100 %, and the size now.
fn interface_size_row(size: u16, cx: &App) -> Div {
    use crate::app::shortcuts::command_hint;
    let keys = format!(
        "{} {} · {} {} · {} {}",
        command_hint("=", cx),
        language::text(cx, "settings.appearance.theme.size_keys_bigger"),
        command_hint("-", cx),
        language::text(cx, "settings.appearance.theme.size_keys_smaller"),
        command_hint("0", cx),
        language::text(cx, "settings.appearance.theme.size_keys_resets")
    );
    setting(
        language::text(cx, "settings.appearance.theme.interface_size"),
        Some(keys.into()),
        h_flex()
            .gap_2()
            .when(size != interface_size::DEFAULT, |d| {
                d.child(
                    ActionButton::new("interface-reset")
                        .small()
                        .secondary()
                        .label(language::text(cx, "settings.appearance.theme.size_reset"))
                        .on_click(|_, _, cx| {
                            themes::set_interface_size(interface_size::DEFAULT, cx)
                        }),
                )
            })
            .child(
                h_flex()
                    .gap_1()
                    .p_0p5()
                    .rounded_lg()
                    .bg(ui::well())
                    .border_1()
                    .border_color(ui::border())
                    .child(
                        ActionButton::new("interface-smaller")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(IconName::Minus))
                            .tooltip(language::text(cx, "settings.appearance.theme.size_smaller"))
                            .disabled(size <= interface_size::MIN)
                            .on_click(move |_, _, cx| {
                                themes::set_interface_size(interface_size::smaller(size), cx)
                            }),
                    )
                    .child(
                        div()
                            .w(rems(48. / 16.))
                            .text_center()
                            .text_size(ui::code_rems(13.))
                            .font_family(ui::mono())
                            .text_color(ui::fg())
                            .child(format!("{size}%")),
                    )
                    .child(
                        ActionButton::new("interface-bigger")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(IconName::Plus))
                            .tooltip(language::text(cx, "settings.appearance.theme.size_bigger"))
                            .disabled(size >= interface_size::MAX)
                            .on_click(move |_, _, cx| {
                                themes::set_interface_size(interface_size::bigger(size), cx)
                            }),
                    ),
            ),
    )
}
