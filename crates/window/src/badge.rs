//! OCD's own sign, until there is a real logo: four squares, one of them empty.
use gpui::{Div, div, linear_color_stop, linear_gradient, prelude::*, px, rgb};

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
