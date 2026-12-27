//! OCD's own sign, until there is a real logo: four squares, one of them empty.
use gpui::{App, Div, Hsla, div, linear_color_stop, linear_gradient, prelude::*, px, rgb};
use gpui_winui::active_theme;
use gpui_winui::theme::ThemeVariant;

/// A light touch of the sign's colour. A contrast theme has no such thing.
pub fn tint(cx: &App) -> Option<Hsla> {
    let strength = match active_theme(cx).variant() {
        ThemeVariant::HighContrast => return None,
        ThemeVariant::Dark => 0.16,
        ThemeVariant::Light => 0.12,
    };
    Some(Hsla::from(rgb(0x2EA8FF)).opacity(strength))
}

pub fn badge(size: f32) -> Div {
    let part = size * 0.24;
    let tile = |is_full: bool| {
        let tile = div().size(px(part)).rounded(px(size * 0.04));
        if is_full { tile.bg(gpui::white()) } else { tile.border(px((size / 32.).max(1.))).border_color(gpui::white()) }
    };
    let row = |last: bool| div().flex().gap(px(size * 0.08)).child(tile(true)).child(tile(last));
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 0.2))
        .bg(linear_gradient(160., linear_color_stop(rgb(0x2EA8FF), 0.), linear_color_stop(rgb(0x0A5FC4), 1.)))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(size * 0.08))
        .child(row(true))
        .child(row(false))
}
