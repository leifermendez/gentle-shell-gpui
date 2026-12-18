//! On-demand brand sheet for the active BBC Shell theme. Swatches come
//! from the same resolved palette used to draw the workspace.

use super::SettingsView;
use crate::shared::{language::text, themes, ui};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

impl SettingsView {
    pub(super) fn brandkit(&self, cx: &mut Context<Self>) -> Div {
        let mut sheet = v_flex().gap_3().pt_2().min_w_0().child(
            h_flex()
                .id("brand-sheet")
                .gap_2()
                .cursor_pointer()
                .text_sm()
                .text_color(ui::fg())
                .child(
                    Icon::new(if self.brandkit_open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .small(),
                )
                .child(text(cx, "settings.appearance.themes.brandkit"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.brandkit_open = !this.brandkit_open;
                    cx.notify();
                })),
        );
        if !self.brandkit_open {
            return sheet;
        }
        let p = themes::palette(|p| *p);
        let mut art = h_flex().flex_wrap().gap_2();
        for (light, symbol) in [(true, false), (false, false), (true, true), (false, true)] {
            art = art.child(
                h_flex()
                    .flex_1()
                    .min_w(rems(if symbol { 5. } else { 11. }))
                    .h(rems(6.))
                    .justify_center()
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(rgb(if light { 0xffffff } else { 0x0d1117 }))
                    .border_1()
                    .border_color(p.border)
                    .child(ui::brand_art(light, symbol, if symbol { 48. } else { 26. })),
            );
        }
        sheet = sheet.child(art);
        let mut swatches = h_flex().flex_wrap().gap_2();
        let copy = text(cx, "session.view.copy");
        for (key, color) in [
            ("bg", p.window_bg),
            ("card", p.surface),
            ("chip", p.raised),
            ("line", p.border),
            ("control", p.control),
            ("strong", p.border_strong),
            ("ink", p.fg),
            ("muted", p.muted),
            ("primary", p.primary),
            ("info", p.info),
            ("success", p.success),
            ("warn", p.warning),
            ("error", p.danger),
        ] {
            let c = color.to_rgb();
            let byte = |n: f32| (255. * n).round() as u8;
            let hex = format!("#{:02X}{:02X}{:02X}", byte(c.r), byte(c.g), byte(c.b));
            let tip = format!("{copy} {hex}");
            swatches = swatches.child(
                v_flex()
                    .id(key)
                    .cursor_pointer()
                    .gap_1()
                    .w(rems(6.))
                    .p_1()
                    .rounded_lg()
                    .text_xs()
                    .font_family(ui::mono())
                    .hover(|d| d.bg(p.raised))
                    .child(
                        div()
                            .h_8()
                            .rounded_md()
                            .bg(color.alpha(1.))
                            .border_1()
                            .border_color(p.border),
                    )
                    .child(div().text_color(p.muted).child(format!("--{key}")))
                    .child(div().text_color(p.fg).child(hex.clone()))
                    .tooltip(move |window, cx| ui::tooltip(tip.clone()).build(window, cx))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(hex.clone()))
                    }),
            );
        }
        let mut samples = h_flex().gap_3().flex_wrap().py_2();
        let unit = text(cx, "workspace.badge.preview.unit");
        for (radius, level) in [
            (4., ui::Elevation::Card),
            (8., ui::Elevation::Floating),
            (14., ui::Elevation::Modal),
        ] {
            samples = samples.child(
                div()
                    .px_4()
                    .py_2()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .rounded(rems(radius / 16.))
                    .shadow(ui::elevation(level))
                    .font_family(ui::mono())
                    .text_xs()
                    .child(format!("{radius} {unit}")),
            );
        }
        sheet
            .child(swatches)
            .child(
                div()
                    .truncate()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(cx.theme().font_family.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_sm()
                    .font_family(ui::mono())
                    .child(ui::mono()),
            )
            .child(samples)
    }
}
