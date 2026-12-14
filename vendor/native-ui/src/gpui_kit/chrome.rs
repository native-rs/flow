//! Window chrome: root frame, titlebar, sidebar, toolbar, status bar.

use super::{NativeTheme, gpui_rgb, gpui_rgba};
use crate::{ColorScheme, Theme};
use gpui::{Div, SharedString, div, prelude::*, px};

impl NativeTheme {
    fn canvas_alpha(&self) -> u8 {
        let opacity = match self.scheme {
            ColorScheme::Light => Theme::BACKDROP.light_opacity,
            ColorScheme::Dark => Theme::BACKDROP.dark_opacity,
        };
        (opacity.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    /// Root window container: translucent `canvas` tint over the system backdrop.
    pub fn window_surface(&self) -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui_rgba(self.tokens.colors.canvas, self.canvas_alpha()))
            .text_color(gpui_rgb(self.tokens.colors.ink))
            .font_family(self.tokens.typography.family)
            .text_size(px(f32::from(self.tokens.typography.body_size)))
    }

    /// The native. mark: two equal bars with an offset and a dot, on a 24 × 24 grid.
    pub fn mark(&self, size: f32) -> Div {
        let unit = size / 24.0;
        let ink = gpui_rgb(self.tokens.colors.ink);
        let bar = |x: f32, y: f32| {
            div()
                .absolute()
                .left(px(x * unit))
                .top(px(y * unit))
                .w(px(13.0 * unit))
                .h(px(5.6 * unit))
                .rounded(px(2.8 * unit))
                .bg(ink)
        };
        div()
            .relative()
            .flex_shrink_0()
            .size(px(size))
            .child(bar(3.0, 5.2))
            .child(bar(8.0, 13.2))
            .child(
                div()
                    .absolute()
                    .left(px(2.2 * unit))
                    .top(px(13.8 * unit))
                    .size(px(4.4 * unit))
                    .rounded(px(2.2 * unit))
                    .bg(ink),
            )
    }

    /// Titlebar with app title and right-aligned action slot.
    pub fn titlebar(&self, title: impl Into<SharedString>, subtitle: Option<SharedString>) -> Div {
        let mut left = div()
            .flex()
            .items_center()
            .gap(px(f32::from(self.tokens.metrics.gap_sm)))
            .child(
                div()
                    .text_size(px(f32::from(self.tokens.typography.body_size)))
                    .text_color(gpui_rgb(self.tokens.colors.ink))
                    .child(title.into()),
            );
        if let Some(sub) = subtitle {
            left = left.child(
                div()
                    .text_size(px(f32::from(self.tokens.typography.secondary_size)))
                    .text_color(gpui_rgb(self.tokens.colors.muted))
                    .child(sub),
            );
        }
        div()
            .h(px(f32::from(self.tokens.metrics.toolbar_height)))
            .w_full()
            .px(px(f32::from(self.tokens.metrics.gap_md)))
            .bg(gpui_rgba(self.tokens.colors.canvas, self.canvas_alpha()))
            .border_b_1()
            .border_color(gpui_rgb(self.tokens.colors.rule))
            .flex()
            .items_center()
            .justify_between()
            .child(left)
    }

    /// Left navigation rail (`sidebar_width` wide, `panel` surface).
    pub fn sidebar(&self) -> Div {
        div()
            .w(px(f32::from(self.tokens.metrics.sidebar_width)))
            .h_full()
            .p(px(f32::from(self.tokens.metrics.gap_sm)))
            .bg(gpui_rgb(self.tokens.colors.panel))
            .border_r_1()
            .border_color(gpui_rgb(self.tokens.colors.rule))
            .flex()
            .flex_col()
            .gap(px(f32::from(self.tokens.metrics.gap_xs)))
    }

    /// Horizontal command toolbar (`toolbar_height`, `paper` surface).
    pub fn toolbar(&self) -> Div {
        div()
            .h(px(f32::from(self.tokens.metrics.toolbar_height)))
            .w_full()
            .px(px(f32::from(self.tokens.metrics.gap_md)))
            .bg(gpui_rgb(self.tokens.colors.paper))
            .border_b_1()
            .border_color(gpui_rgb(self.tokens.colors.rule))
            .flex()
            .items_center()
            .gap(px(f32::from(self.tokens.metrics.gap_sm)))
    }

    /// Compact bottom status bar.
    pub fn status_bar(&self, left: impl Into<SharedString>, right: impl Into<SharedString>) -> Div {
        div()
            .h(px(f32::from(self.tokens.metrics.compact_height)))
            .w_full()
            .px(px(f32::from(self.tokens.metrics.gap_md)))
            .bg(gpui_rgba(self.tokens.colors.canvas, self.canvas_alpha()))
            .border_t_1()
            .border_color(gpui_rgb(self.tokens.colors.rule))
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(f32::from(self.tokens.typography.caption_size)))
            .text_color(gpui_rgb(self.tokens.colors.muted))
            .gap(px(f32::from(self.tokens.metrics.gap_sm)))
            .child(div().min_w_0().flex_1().truncate().child(left.into()))
            .child(div().flex_shrink_0().child(right.into()))
    }
}
