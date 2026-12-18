//! A workspace's badge: an uploaded logo, a chosen icon or its initials, on a
//! theme color (one its name picks, or one chosen), as the sidebar and the
//! title bar's workspace chip show it. The workspace menu's "Badge…" item
//! opens the picker, which also takes a logo file.

use super::*;
use crate::features::workspaces::{BadgeBackground, BadgeColor, BadgeIcon, BadgeShape};
use crate::shared::button::ActionButton;
use crate::shared::language;
use std::sync::Arc;

/// The picker's width, in px at 100 %: eight 30 px cells and their gaps.
const PICKER_WIDTH: f32 = 300.;
const CELL: f32 = 30.;

/// What a workspace's badge shows and in which color.
#[derive(Clone)]
pub(super) struct Mark {
    name: SharedString,
    badge: Badge,
}

impl Mark {
    pub fn of(space: &Space) -> Self {
        Self {
            name: space.name.clone().into(),
            badge: space.badge.clone(),
        }
    }

    /// The chosen color, else the one the name picks; both follow the theme.
    pub fn hue(&self) -> Hsla {
        badge_hue(
            self.badge
                .color
                .unwrap_or_else(|| BadgeColor::for_name(&self.name)),
        )
    }

    /// The uploaded logo, when there is one and its file is readable.
    pub fn logo_image(&self) -> Option<Arc<gpui_kit::Image>> {
        let name = self.badge.logo.as_deref()?;
        let image = logo::image(name);
        // A file deleted behind the app's back falls back to the initials.
        if image.is_none() {
            logo::forget(name);
        }
        image
    }

    /// The chosen icon, or the first `letters` initials, about `size` px
    /// tall, in `color`.
    pub fn glyph(&self, size: f32, letters: usize, color: Hsla) -> AnyElement {
        match self.badge.icon {
            Some(icon) => Icon::new(icon.icon())
                .size(rems(size * 1.15 / 16.))
                .text_color(color)
                .into_any_element(),
            None => div()
                .text_size(rems(size / 16.))
                .font_weight(FontWeight::BOLD)
                .line_height(relative(1.))
                .text_color(color)
                .child(initials(&self.name, letters))
                .into_any_element(),
        }
    }
}

/// Draws `mark` in a `size` px square tile: its logo filling the tile, with
/// the badge's background behind it, or its glyph on the name's color.
pub(super) fn badge_tile(mark: &Mark, size: f32, radius: f32, letters: usize) -> Div {
    let color = mark.hue();
    let square = div()
        .size(rems(size / 16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(rems(radius / 16.))
        .overflow_hidden()
        .bg(color.opacity(0.18));
    match mark.logo_image() {
        Some(image) => shaped(square, &mark.badge)
            .when_some(background_of(mark.badge.background), |d, behind| {
                d.bg(behind)
            })
            .child(
                gpui_kit::img(image)
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            ),
        None => shaped(square, &mark.badge).child(mark.glyph(size * 0.58, letters, color)),
    }
}

/// "1.2 KB": a file's weight, as the picker shows it.
fn kb(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.)
    }
}

/// Rounds `div` as `badge`'s shape asks: a theme-radius square, or a circle.
fn shaped(div: Div, badge: &Badge) -> Div {
    match badge.shape {
        BadgeShape::Square => div,
        BadgeShape::Circle => div.rounded_full(),
    }
}

/// What sits behind a logo, so a transparent PNG stays legible.
fn background_of(background: BadgeBackground) -> Option<Hsla> {
    match background {
        BadgeBackground::None => None,
        BadgeBackground::Light => Some(gpui_kit::rgb(0xffffff).into()),
        BadgeBackground::Dark => Some(gpui_kit::rgb(0x111827).into()),
    }
}

pub(super) fn badge_hue(color: BadgeColor) -> Hsla {
    match color {
        BadgeColor::Accent => ui::accent(),
        BadgeColor::Info => ui::info(),
        BadgeColor::Teal => ui::teal(),
        BadgeColor::Success => ui::success(),
        BadgeColor::Champagne => ui::champagne(),
        BadgeColor::Warning => ui::warning(),
        BadgeColor::Danger => ui::danger(),
        BadgeColor::Purple => ui::purple(),
    }
}

/// The first letters of a workspace's first `words` words, uppercase.
pub(super) fn initials(name: &str, words: usize) -> String {
    let mut out: String = name
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| word.chars().next())
        .take(words)
        .flat_map(char::to_uppercase)
        .collect();
    if out.is_empty() {
        out.push('·');
    } else if out.chars().count() < words {
        // One word: its second letter, lowercase, as in "Se" or "Fe".
        if let Some(second) = name.chars().filter(|c| c.is_alphanumeric()).nth(1) {
            out.extend(second.to_lowercase());
        }
    }
    out
}

/// The small square badge of the title bar's workspace chip and the tree
/// navigators.
pub(super) fn workspace_avatar(mark: &Mark) -> Div {
    badge_tile(mark, 18., 5., 1)
}

/// Use a neutral monogram for an uncustomized BBC workspace. Keep the
/// user's chosen logo, shape, color or icon when they have set one.
pub(super) fn navigator_avatar(mark: &Mark, current: bool) -> Div {
    if !ui::bbc() {
        return workspace_avatar(mark);
    }
    if mark.badge.logo.is_some() || mark.badge.icon.is_some() || mark.badge.color.is_some() {
        return badge_tile(mark, 32., 8., 1);
    }
    shaped(
        h_flex()
            .flex_none()
            .size(rems(32. / 16.))
            .justify_center()
            .rounded(rems(8. / 16.))
            .border_1()
            .border_color(if current {
                ui::border_strong()
            } else {
                ui::border()
            })
            .bg(if current { ui::surface() } else { ui::raised() })
            .font_family(ui::mono())
            .font_weight(FontWeight::MEDIUM)
            .text_size(rems(11. / 16.))
            .text_color(if current { ui::fg() } else { ui::muted() })
            .child(initials(&mark.name, 2)),
        &mark.badge,
    )
}

impl Workspace {
    /// Open the badge picker for workspace `index` at `position`.
    pub(super) fn open_badge_picker(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        self.badge_picker = Some((index, position));
        crate::features::browser::popover_open("workspace-badge", true, window, cx);
        cx.notify();
    }

    pub(super) fn close_badge_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.badge_picker.take().is_some() {
            crate::features::browser::popover_open("workspace-badge", false, window, cx);
            cx.notify();
        }
    }

    fn set_space_badge(&mut self, index: usize, badge: Badge, cx: &mut Context<Self>) {
        let Some(space) = self.spaces.get_mut(index) else {
            return;
        };
        if space.badge != badge {
            space.badge = badge;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    /// The picker: the badge's preview, an icon grid (initials first) and the
    /// theme's colors (the name's own first). Changes apply at once.
    pub(super) fn render_badge_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (index, position) = self.badge_picker?;
        let Some(space) = self.spaces.get(index) else {
            self.close_badge_picker(window, cx);
            return None;
        };
        let mark = Mark::of(space);
        let badge = space.badge.clone();
        let hue = mark.hue();
        let cell = |id: ElementId, selected: bool, tip: SharedString| {
            div()
                .id(id)
                .size(rems(CELL / 16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_lg()
                .border_1()
                .cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .map(|d| {
                    if selected {
                        d.bg(hue.opacity(0.2)).border_color(hue.opacity(0.55))
                    } else {
                        d.border_color(gpui_kit::transparent_black())
                            .hover(|s| s.bg(ui::surface_hover()))
                    }
                })
        };
        let initials_click = badge.clone();
        let mut icons = h_flex().flex_wrap().gap_1().child(
            cell(
                "badge-initials".into(),
                badge.icon.is_none(),
                language::text(cx, "workspace.badge.initials").into(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_space_badge(
                    index,
                    Badge {
                        icon: None,
                        ..initials_click.clone()
                    },
                    cx,
                )
            }))
            .child(
                div()
                    .text_size(rems(11. / 16.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(relative(1.))
                    .text_color(if badge.icon.is_none() {
                        hue
                    } else {
                        ui::muted()
                    })
                    .child(initials(&mark.name, 2)),
            ),
        );
        for (i, icon) in BadgeIcon::ALL.into_iter().enumerate() {
            let icon_click = badge.clone();
            let selected = badge.icon == Some(icon);
            icons = icons.child(
                cell(
                    ("badge-icon", i).into(),
                    selected,
                    format!("{icon:?}").into(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let badge = Badge {
                        icon: Some(icon),
                        ..icon_click.clone()
                    };
                    this.set_space_badge(index, badge, cx)
                }))
                .child(Icon::new(icon.icon()).small().text_color(if selected {
                    hue
                } else {
                    ui::muted()
                })),
            );
        }
        let swatch = |id: ElementId, color: Hsla, selected: bool, tip: SharedString| {
            div()
                .id(id)
                .p(px(2.))
                .rounded_full()
                .border_2()
                .border_color(if selected {
                    ui::fg()
                } else {
                    gpui_kit::transparent_black()
                })
                .cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(
                    div()
                        .size(rems(18. / 16.))
                        .rounded_full()
                        .bg(color)
                        .hover(|s| s.opacity(0.8)),
                )
        };
        let auto_click = badge.clone();
        let auto = badge_hue(BadgeColor::for_name(&mark.name));
        let mut colors = h_flex().flex_wrap().gap_0p5().child(
            swatch(
                "badge-color-auto".into(),
                auto,
                badge.color.is_none(),
                language::text(cx, "workspace.badge.from_name").into(),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_space_badge(
                    index,
                    Badge {
                        color: None,
                        ..auto_click.clone()
                    },
                    cx,
                )
            })),
        );
        for (i, color) in BadgeColor::ALL.into_iter().enumerate() {
            let color_click = badge.clone();
            colors = colors.child(
                swatch(
                    ("badge-color", i).into(),
                    badge_hue(color),
                    badge.color == Some(color),
                    color.label(cx).into(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let badge = Badge {
                        color: Some(color),
                        ..color_click.clone()
                    };
                    this.set_space_badge(index, badge, cx)
                })),
            );
        }
        let island = ui::island(cx)
            .occlude()
            .w(rems(PICKER_WIDTH / 16.))
            .p_3()
            .gap_2()
            .on_mouse_down_out(
                cx.listener(|this, _, window, cx| this.close_badge_picker(window, cx)),
            )
            .child(
                h_flex()
                    .gap_2p5()
                    .pb_1()
                    .child(
                        div()
                            .size(rems(36. / 16.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .bg(hue.opacity(0.18))
                            .child(mark.glyph(15., 2, hue)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ui::fg())
                                    .child(mark.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(ui::faint())
                                    .child(language::text(cx, "workspace.badge.theme")),
                            ),
                    )
                    .when(!badge.is_default(), |d| {
                        d.child(
                            ActionButton::new("badge-reset")
                                .xsmall()
                                .label(language::text(cx, "workspace.badge.reset"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_space_badge(index, Badge::default(), cx)
                                })),
                        )
                    }),
            )
            .child(ui::section_label(language::text(
                cx,
                "workspace.badge.icon",
            )))
            .child(icons)
            .child(div().pt_1().child(ui::section_label(language::text(
                cx,
                "workspace.badge.color",
            ))))
            .child(colors);
        let logo_section = match mark.badge.logo.clone() {
            Some(name) => {
                let details = logo::details(&name);
                self.render_logo_file(index, &mark, &name, details, cx)
            }
            None => self.render_logo_drop(index, cx),
        };
        let island = island
            .child(logo_section)
            .when(mark.badge.has_logo(), |d| {
                d.child(self.badge_previews(&mark, cx))
                    .child(self.shape_row(index, &mark, cx))
                    .child(self.background_row(index, &mark, cx))
            })
            .when_some(self.badge_logo_note.clone(), |d, note| {
                d.child(div().text_xs().text_color(ui::danger()).child(note))
            });
        Some(
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(ui::popover_in("workspace-badge-in", island)),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    /// The drop zone: pick a file, or drop one on it.
    fn render_logo_drop(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let hint = language::text(cx, "workspace.badge.logo.hint");
        v_flex()
            .id("badge-logo-drop")
            .w_full()
            .items_center()
            .gap_1p5()
            .py_4()
            .rounded_lg()
            .border_1()
            .border_color(ui::border_strong())
            .bg(ui::well())
            .cursor_pointer()
            .hover(|d| d.bg(ui::surface_hover()))
            .on_click(
                cx.listener(move |this, _, window, cx| this.pick_badge_logo(index, window, cx)),
            )
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                let picked = paths.paths().first().cloned();
                if let Some(path) = picked {
                    this.accept_badge_logo(index, path, window, cx);
                }
            }))
            .child(Icon::new(IconName::Image).text_color(ui::muted()))
            .child(
                div()
                    .text_sm()
                    .text_color(ui::muted())
                    .child(language::text(cx, "workspace.badge.logo.pick")),
            )
            .child(
                div()
                    .font_family(ui::mono())
                    .text_size(rems(10.5 / 16.))
                    .text_color(ui::faint())
                    .child(hint),
            )
            .into_any_element()
    }

    /// The uploaded logo's row: its tile, its file, what it weighs, and the
    /// button that takes it out.
    fn render_logo_file(
        &self,
        index: usize,
        mark: &Mark,
        name: &str,
        details: Option<(u64, u32)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let facts = match details {
            Some((bytes, side)) => format!("{} · {side}×{side}", kb(bytes)),
            None => language::text(cx, "workspace.badge.logo.missing"),
        };
        let remove = mark.badge.clone();
        h_flex()
            .gap_2p5()
            .p_2()
            .rounded_lg()
            .border_1()
            .border_color(ui::border())
            .child(badge_tile(mark, 32., 8., 2))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(ui::fg())
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .font_family(ui::mono())
                            .text_size(rems(10.5 / 16.))
                            .text_color(ui::faint())
                            .child(facts),
                    ),
            )
            .child(
                ActionButton::new("badge-logo-remove")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(IconName::Trash))
                    .tooltip(language::text(cx, "workspace.badge.logo.remove"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let badge = Badge {
                            logo: None,
                            ..remove.clone()
                        };
                        this.badge_logo_note = None;
                        this.set_space_badge(index, badge, cx);
                    })),
            )
            .into_any_element()
    }

    /// The logo at the sizes a badge is drawn: the sidebar's 18 px first.
    fn badge_previews(&self, mark: &Mark, cx: &App) -> Div {
        let sizes = [(48., 10.), (32., 8.), (24., 6.), (18., 5.), (16., 4.)];
        v_flex()
            .gap_1p5()
            .child(ui::section_label(language::text(
                cx,
                "workspace.badge.preview",
            )))
            .child(h_flex().items_end().gap_3().children(sizes.into_iter().map(
                |(size, radius)| {
                    v_flex()
                        .items_center()
                        .gap_1()
                        .child(badge_tile(mark, size, radius, 2))
                        .child(
                            div()
                                .font_family(ui::mono())
                                .text_size(rems(10. / 16.))
                                .text_color(ui::faint())
                                .child(format!(
                                    "{size:.0} {}",
                                    language::text(cx, "workspace.badge.preview.unit")
                                )),
                        )
                },
            )))
    }

    /// Square or circle, for the logo only.
    fn shape_row(&self, index: usize, mark: &Mark, cx: &mut Context<Self>) -> Div {
        let current = mark.badge.shape;
        h_flex()
            .gap_2()
            .child(div().flex_1().child(ui::section_label(language::text(
                cx,
                "workspace.badge.shape",
            ))))
            .children(BadgeShape::ALL.into_iter().map(|shape| {
                let badge = mark.badge.clone();
                let selected = shape == current;
                ActionButton::new(ElementId::Name(
                    format!("badge-shape-{}", shape as usize).into(),
                ))
                .xsmall()
                .when(!selected, |b| b.ghost())
                .label(shape.label(cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = Badge {
                        shape,
                        ..badge.clone()
                    };
                    this.set_space_badge(index, next, cx);
                }))
            }))
    }

    /// What sits behind the logo.
    fn background_row(&self, index: usize, mark: &Mark, cx: &mut Context<Self>) -> Div {
        let current = mark.badge.background;
        h_flex()
            .gap_2()
            .child(div().flex_1().child(ui::section_label(language::text(
                cx,
                "workspace.badge.background",
            ))))
            .children(BadgeBackground::ALL.into_iter().map(|background| {
                let badge = mark.badge.clone();
                let selected = background == current;
                ActionButton::new(ElementId::Name(
                    format!("badge-background-{}", background as usize).into(),
                ))
                .xsmall()
                .when(!selected, |b| b.ghost())
                .label(background.label(cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let next = Badge {
                        background,
                        ..badge.clone()
                    };
                    this.set_space_badge(index, next, cx);
                }))
            }))
    }

    /// Asks for a logo file: one SVG or PNG, through the system's picker.
    fn pick_badge_logo(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = language::text(cx, "workspace.badge.logo.pick");
        let paths = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.accept_badge_logo(index, path, window, cx)
            });
        })
        .detach();
    }

    /// Checks a picked or dropped file and, when it is a logo, stores it and
    /// shows it on the workspace. Anything else says why in the picker.
    fn accept_badge_logo(
        &mut self,
        index: usize,
        path: std::path::PathBuf,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => {
                self.badge_logo_note = Some(logo::Refused::Unreadable.text(cx));
                cx.notify();
                return;
            }
        };
        if let Err(refused) = logo::check(&bytes) {
            self.badge_logo_note = Some(refused.text(cx));
            cx.notify();
            return;
        }
        let name = logo::name_for(&path, &bytes);
        if logo::store(&name, &bytes).is_err() {
            self.badge_logo_note = Some(logo::Refused::Unreadable.text(cx));
            cx.notify();
            return;
        }
        logo::forget(&name);
        self.badge_logo_note = None;
        let Some(space) = self.spaces.get(index) else {
            return;
        };
        let badge = Badge {
            logo: Some(name),
            ..space.badge.clone()
        };
        self.set_space_badge(index, badge, cx);
    }
}
